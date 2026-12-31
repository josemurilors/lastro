//! Sessões em memória, CSRF, limite de tentativas e entrada.

use std::{
    sync::{Arc, LazyLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use axum::{
    Json,
    extract::{FromRequestParts, Path, State},
    http::{HeaderMap, Method, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    acesso::Visao,
    erro::{Corpo, Erro},
    estado::{ContaLocal, Estado},
    identidade::{AuthProvider, Fonte, Identidade, LdapAuthProvider, LocalAuthProvider},
};

const DURACAO: Duration = Duration::from_secs(8 * 3600);
const CONFIRMACAO: Duration = Duration::from_secs(600);
const JANELA: Duration = Duration::from_secs(900);
const POR_LOGIN: usize = 5;
const POR_ENDERECO: usize = 20;

#[derive(Clone)]
pub struct Sessao {
    pub usuario: i64,
    pub login: String,
    pub nome: String,
    /// Como entrou. Não diz nada sobre o que a pessoa pode.
    pub fonte: Fonte,
    /// A conta de `infra/conta-local.sh`: a única que vê tudo sem permissão dada.
    pub emergencia: bool,
    pub grupos: Vec<String>,
    pub csrf: String,
    /// Token de pessoa: o teto do que ele pode. A `Visao` aplica.
    pub escopos: Option<Vec<String>>,
    pub token_id: Option<i64>,
    /// Identifica a sessão na lista; não serve para entrar.
    id: String,
    aparelho: String,
    /// Milissegundos desde 1970.
    entrou: u64,
    usado: u64,
    expira: Instant,
    confirmado_ate: Option<Instant>,
}

fn agora_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub(crate) fn contem(grupos: &[String], grupo: &str) -> bool {
    !grupo.is_empty()
        && grupos
            .iter()
            .any(|g| g.to_lowercase() == grupo.to_lowercase())
}

impl Sessao {
    pub fn por_token(&self) -> bool {
        self.fonte == Fonte::Token
    }

    /// Sessão de um pedido só: sem cookie, sem CSRF e nunca confirmada.
    pub(crate) fn de_token(
        token_id: i64,
        usuario: i64,
        login: String,
        nome: String,
        emergencia: bool,
        escopos: Option<Vec<String>>,
    ) -> Sessao {
        Sessao {
            usuario,
            login,
            nome,
            fonte: Fonte::Token,
            emergencia,
            grupos: Vec::new(),
            csrf: String::new(),
            escopos,
            token_id: Some(token_id),
            id: String::new(),
            aparelho: String::new(),
            entrou: 0,
            usado: 0,
            expira: Instant::now(),
            confirmado_ate: None,
        }
    }

    pub fn confirmado(&self) -> bool {
        self.confirmado_ate.is_some_and(|ate| Instant::now() < ate)
    }

    /// O que a tela precisa saber de quem entrou. Os poderes são lidos agora, do banco.
    async fn descrever(&self, estado: &Estado) -> Result<Value, Erro> {
        let v = Visao::de(estado, self).await?;
        let (provisoria, refeita_por): (bool, Option<String>) = sqlx::query_as(
            "SELECT coalesce(s.vence_em IS NOT NULL, false), r.nome FROM usuarios u
             LEFT JOIN senhas_contas s ON s.usuario_id = u.id
             LEFT JOIN usuarios r ON r.id = s.refeita_por WHERE u.id = $1",
        )
        .bind(self.usuario)
        .fetch_one(&estado.cfg.pool)
        .await?;
        // Nomes das equipes: é com eles que as telas escolhem quem vê.
        let grupos: Vec<String> = sqlx::query_scalar(
            "SELECT nome FROM equipes WHERE id IN (SELECT equipes_de($1)) ORDER BY lower(nome)",
        )
        .bind(self.usuario)
        .fetch_all(&estado.cfg.pool)
        .await?;
        // Resumo para mostrar e para integrações; quem decide o acesso é a `Visao`.
        let papel = if v.administrador {
            "admin"
        } else if v.escreve.is_empty() {
            "viewer"
        } else {
            "editor"
        };
        Ok(json!({
            "role": papel,
            "source": self.fonte.nome(),
            "id": self.usuario,
            "emergencia": self.emergencia,
            "login": self.login,
            "nome": self.nome,
            "tipo": if matches!(self.fonte, Fonte::Ldap(_)) { "pessoa" } else { "local" },
            "grupos": grupos,
            "admin": v.administrador,
            "poderes": v.poderes,
            "provisoria": provisoria,
            "senha_refeita_por": refeita_por,
            "csrf": self.csrf,
        }))
    }
}

pub(crate) fn aleatorio() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("gerador do sistema");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `__Host-` e `Secure` só com HTTPS; sem ele o cookie segue `HttpOnly` e `SameSite=Strict`.
fn cookie(estado: &Estado) -> (&'static str, &'static str) {
    if estado.cfg.endereco.tls {
        ("__Host-sessao", "; Secure")
    } else {
        ("sessao", "")
    }
}

fn token_do_cookie(estado: &Estado, cabecalhos: &HeaderMap) -> Option<String> {
    cabecalhos
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|par| {
            par.trim()
                .strip_prefix(cookie(estado).0)?
                .strip_prefix('=')
                .map(str::to_string)
        })
}

/// Extrator das rotas autenticadas. Em método que escreve, exige `x-csrf`: nenhuma rota
/// precisa lembrar de conferir.
pub struct Autenticado {
    pub token: String,
    pub sessao: Sessao,
}

impl FromRequestParts<Arc<Estado>> for Autenticado {
    type Rejection = Erro;

    async fn from_request_parts(partes: &mut Parts, estado: &Arc<Estado>) -> Result<Self, Erro> {
        let (token, sessao) = match partes.extensions.get::<Sessao>() {
            Some(sessao) => (String::new(), sessao.clone()),
            None => {
                let token = token_do_cookie(estado, &partes.headers).ok_or(Erro::NaoAutenticado)?;
                let sessao = estado.sessoes.lock().unwrap().get_mut(&token).map(|s| {
                    s.usado = agora_ms();
                    s.clone()
                });
                let sessao = sessao
                    .filter(|s| Instant::now() < s.expira)
                    .ok_or(Erro::NaoAutenticado)?;
                if !matches!(partes.method, Method::GET | Method::HEAD)
                    && partes
                        .headers
                        .get("x-csrf")
                        .is_none_or(|v| v.as_bytes() != sessao.csrf.as_bytes())
                {
                    return Err(Erro::Proibido);
                }
                (token, sessao)
            }
        };
        let (ativo, provisoria): (bool, bool) = sqlx::query_as(
            "SELECT u.ativo, coalesce(s.vence_em IS NOT NULL, false) FROM usuarios u
             LEFT JOIN senhas_contas s ON s.usuario_id = u.id WHERE u.id = $1",
        )
        .bind(sessao.usuario)
        .fetch_one(&estado.cfg.pool)
        .await?;
        if !ativo {
            derrubar(estado, sessao.usuario);
            return Err(Erro::NaoAutenticado);
        }
        // A senha inicial só serve para escolher outra.
        if provisoria && !partes.uri.path().starts_with("/sessao") {
            return Err(Erro::Proibido);
        }
        Ok(Autenticado { token, sessao })
    }
}

pub fn derrubar(estado: &Estado, usuario: i64) {
    estado
        .sessoes
        .lock()
        .unwrap()
        .retain(|_, s| s.usuario != usuario);
}

/// Atualiza os grupos das sessões abertas; sem o grupo de acesso, encerra.
pub fn atualizar_grupos(estado: &Estado, usuario: i64, grupos: &[String]) {
    if !contem(grupos, &estado.cfg.grupo_acesso) {
        return derrubar(estado, usuario);
    }
    for s in estado
        .sessoes
        .lock()
        .unwrap()
        .values_mut()
        .filter(|s| s.usuario == usuario)
    {
        s.grupos = grupos.to_vec();
    }
}

/// Endereço de quem pede. O Caddy acrescenta o real no fim e descarta o que o cliente mandou.
fn origem(cabecalhos: &HeaderMap) -> String {
    let todos = cabecalhos
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok());
    todos
        .and_then(|v| v.rsplit(',').next())
        .unwrap_or("-")
        .trim()
        .to_string()
}

/// Conta a tentativa antes de conferir a senha, para pedidos simultâneos não passarem juntos.
/// Devolve as chaves para `acertou`.
pub(crate) fn tentar(
    estado: &Estado,
    cabecalhos: &HeaderMap,
    login: &str,
) -> Result<[String; 2], Erro> {
    let endereco = origem(cabecalhos);
    let chaves = [format!("{endereco} {}", login.to_lowercase()), endereco];
    let agora = Instant::now();
    let mut mapa = estado.tentativas.lock().unwrap();
    mapa.retain(|_, v| {
        v.retain(|t| agora.duration_since(*t) < JANELA);
        !v.is_empty()
    });
    for (chave, limite) in chaves.iter().zip([POR_LOGIN, POR_ENDERECO]) {
        if mapa.get(chave).is_some_and(|v| v.len() >= limite) {
            return Err(Erro::MuitasTentativas);
        }
    }
    for chave in &chaves {
        mapa.entry(chave.clone()).or_default().push(agora);
    }
    Ok(chaves)
}

pub(crate) fn acertou(estado: &Estado, chaves: [String; 2]) {
    let mut mapa = estado.tentativas.lock().unwrap();
    let [login, endereco] = chaves;
    mapa.remove(&login);
    mapa.entry(endereco).or_default().pop();
}

pub fn hash_senha(senha: &str) -> Result<String, String> {
    let hash: PasswordHash = Argon2::default()
        .hash_password(senha.as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(hash.to_string())
}

pub fn hash_valido(hash: &str) -> bool {
    hash.starts_with("$argon2id$") && PasswordHash::new(hash).is_ok()
}

/// Hash que nenhuma senha tem, para gastar o mesmo tempo quando não há com o que comparar.
pub(crate) fn hash_de_ninguem() -> &'static str {
    static HASH: LazyLock<String> = LazyLock::new(|| hash_senha(&aleatorio()).expect("argon2"));
    &HASH
}

pub(crate) async fn conferir_hash(senha: String, hash: String) -> Result<bool, Erro> {
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .verify_password(senha.as_bytes(), hash.as_str())
            .is_ok()
    })
    .await
    .map_err(|e| Erro::Interno(e.to_string()))
}

/// O que amarra a senha trocada ao arquivo: muda se o arquivo for refeito.
fn impressao(conta: &ContaLocal) -> String {
    format!("{}\n{}", conta.login, conta.hash)
}

/// Registra o arquivo na primeira subida e revoga se a impressão mudar depois.
pub(crate) async fn conferir_arquivo_local(
    pool: &sqlx::PgPool,
    conta: &ContaLocal,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    crate::fila::exclusiva(&mut tx).await?;
    sqlx::query(
        "INSERT INTO arquivo_conta_local AS a (impressao) VALUES (sha256(convert_to($1, 'UTF8')))
         ON CONFLICT (unica) DO UPDATE SET impressao = excluded.impressao
         WHERE a.impressao IS DISTINCT FROM excluded.impressao",
    )
    .bind(impressao(conta))
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

/// Hash que vale agora: o trocado pelo painel, se foi sobre o arquivo atual, senão o do arquivo.
/// Erro do banco sobe: cair para o arquivo ressuscitaria a senha antiga.
pub(crate) async fn hash_vigente(estado: &Estado, conta: &ContaLocal) -> Result<String, Erro> {
    let trocado: Option<String> = sqlx::query_scalar(
        "SELECT hash FROM senha_local WHERE arquivo = sha256(convert_to($1, 'UTF8'))",
    )
    .bind(impressao(conta))
    .fetch_optional(&estado.cfg.pool)
    .await?;
    Ok(trocado.unwrap_or_else(|| conta.hash.clone()))
}

pub(crate) async fn hash_da_conta(estado: &Estado, usuario: i64) -> Result<String, Erro> {
    let hash = sqlx::query_scalar("SELECT hash FROM senhas_contas WHERE usuario_id = $1")
        .bind(usuario)
        .fetch_one(&estado.cfg.pool)
        .await?;
    Ok(hash)
}

#[derive(Deserialize)]
pub struct Credenciais {
    pub(crate) login: String,
    pub(crate) senha: String,
}

impl Credenciais {
    /// Senha vazia nunca chega ao AD: lá um bind sem senha é anônimo e "funciona".
    fn plausiveis(&self) -> bool {
        !self.login.is_empty()
            && !self.senha.is_empty()
            && self.login.len() <= 128
            && self.senha.len() <= 1024
    }
}

pub(crate) async fn auditar(
    estado: &Estado,
    ator: Option<i64>,
    acao: &str,
    detalhes: Value,
) -> Result<(), Erro> {
    sqlx::query("SELECT auditar($1, $2, coalesce('usuario:' || $1, 'sessao'), $3)")
        .bind(ator)
        .bind(acao)
        .bind(detalhes)
        .execute(&estado.cfg.pool)
        .await?;
    Ok(())
}

/// Audita sem gravar o que foi digitado: num login desconhecido pode ter vindo uma senha.
async fn falhou(estado: &Estado, cabecalhos: &HeaderMap, login: &str) -> Result<Erro, Erro> {
    let conhecido: Option<i64> =
        sqlx::query_scalar("SELECT id FROM usuarios WHERE ativo AND lower(login) = lower($1)")
            .bind(login)
            .fetch_optional(&estado.cfg.pool)
            .await?;
    auditar(
        estado,
        conhecido,
        "sessao.falhou",
        json!({ "conhecido": conhecido.is_some(), "origem": origem(cabecalhos) }),
    )
    .await?;
    Ok(Erro::NaoAutenticado)
}

/// Abre a sessão de quem já foi identificado e devolve o cookie.
pub(crate) async fn abrir(
    estado: &Estado,
    cabecalhos: &HeaderMap,
    quem: Identidade,
) -> Result<Response, Erro> {
    let Identidade {
        usuario,
        login,
        nome,
        fonte,
        emergencia,
        grupos,
        conferido,
    } = quem;
    let token = aleatorio();
    let sessao = Sessao {
        usuario,
        login,
        nome,
        fonte,
        emergencia,
        grupos,
        csrf: aleatorio(),
        escopos: None,
        token_id: None,
        id: aleatorio()[..16].to_string(),
        aparelho: cabecalhos
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect(),
        entrou: agora_ms(),
        usado: agora_ms(),
        expira: Instant::now() + DURACAO,
        confirmado_ate: None,
    };
    let corpo = sessao.descrever(estado).await?;
    let anterior = token_do_cookie(estado, cabecalhos);
    {
        let mut sessoes = estado.sessoes.lock().unwrap();
        let agora = Instant::now();
        sessoes.retain(|_, s| agora < s.expira);
        if let Some(anterior) = anterior {
            sessoes.remove(&anterior);
        }
        sessoes.insert(token.clone(), sessao);
    }
    // Com a sessão já na lista: se a senha foi trocada ou refeita enquanto a antiga era conferida,
    // ou quem trocou a derruba, ou esta leitura já vê o hash novo.
    if let Some(conferido) = conferido {
        let vigente = match &estado.cfg.local {
            Some(conta) if emergencia => hash_vigente(estado, conta).await?,
            _ => hash_da_conta(estado, usuario).await?,
        };
        if vigente != conferido {
            estado.sessoes.lock().unwrap().remove(&token);
            return Err(Erro::NaoAutenticado);
        }
    }
    let (nome_do_cookie, seguro) = cookie(estado);
    let biscoito = format!("{nome_do_cookie}={token}; Path=/; HttpOnly{seguro}; SameSite=Strict");
    Ok(([(header::SET_COOKIE, biscoito)], Json(corpo)).into_response())
}

/// Entrada por senha, igual para qualquer provedor: limite de tentativas, auditoria e sessão.
async fn entrar_com(
    estado: &Estado,
    cabecalhos: &HeaderMap,
    provedor: impl AuthProvider,
    c: Credenciais,
    acao: &str,
) -> Result<Response, Erro> {
    if !c.plausiveis() {
        return Err(Erro::NaoAutenticado);
    }
    let chaves = tentar(estado, cabecalhos, &c.login)?;
    let login = c.login.clone();
    let quem = match provedor.autenticar(estado, c).await {
        Ok(quem) => quem,
        Err(Erro::NaoAutenticado) => return Err(falhou(estado, cabecalhos, &login).await?),
        Err(e) => {
            acertou(estado, chaves); // queda do AD ou do banco não conta contra quem tenta
            return Err(e);
        }
    };
    acertou(estado, chaves);
    let detalhes = match quem.fonte {
        Fonte::Ldap(_) => json!({}),
        _ => json!({ "alerta": quem.emergencia }),
    };
    auditar(estado, Some(quem.usuario), acao, detalhes).await?;
    abrir(estado, cabecalhos, quem).await
}

pub async fn entrar(
    State(estado): State<Arc<Estado>>,
    cabecalhos: HeaderMap,
    Corpo(c): Corpo<Credenciais>,
) -> Result<Response, Erro> {
    let Some(diretorio) = &estado.cfg.diretorio else {
        return Err(Erro::NaoAutenticado);
    };
    let provedor = LdapAuthProvider(diretorio.as_ref());
    entrar_com(&estado, &cabecalhos, provedor, c, "sessao.entrou").await
}

pub async fn entrar_local(
    State(estado): State<Arc<Estado>>,
    cabecalhos: HeaderMap,
    Corpo(c): Corpo<Credenciais>,
) -> Result<Response, Erro> {
    entrar_com(&estado, &cabecalhos, LocalAuthProvider, c, "sessao.local").await
}

/// Cria ou atualiza o usuário da conta local; desativada não entra.
pub(crate) async fn usuario_local(estado: &Estado, login: &str) -> Result<i64, Erro> {
    let (id, ativo): (i64, bool) = sqlx::query_as(
        "INSERT INTO usuarios (login, nome, tipo, emergencia) VALUES ($1, $1, 'local', true)
         ON CONFLICT (emergencia) WHERE emergencia DO UPDATE SET login = excluded.login, nome = excluded.nome
         RETURNING id, ativo",
    )
    .bind(login)
    .fetch_one(&estado.cfg.pool)
    .await?;
    ativo.then_some(id).ok_or(Erro::NaoAutenticado)
}

/// Id da conta local, autora do que a linha de comando grava. Só para quem já opera o servidor:
/// não confere senha.
pub(crate) async fn autor_local(estado: &Estado) -> Result<i64, Erro> {
    let conta = estado.cfg.local.as_ref().ok_or(Erro::NaoAutenticado)?;
    usuario_local(estado, &conta.login).await
}

/// Sessão da conta de emergência para a linha de comando, que não abre sessão no servidor.
pub(crate) fn sessao_local(usuario: i64) -> Sessao {
    Sessao {
        usuario,
        login: String::new(),
        nome: String::new(),
        fonte: Fonte::Local,
        emergencia: true,
        grupos: Vec::new(),
        csrf: String::new(),
        escopos: None,
        token_id: None,
        id: String::new(),
        aparelho: String::new(),
        entrou: 0,
        usado: 0,
        expira: Instant::now() + DURACAO,
        confirmado_ate: None,
    }
}

pub async fn quem_sou(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
) -> Result<Json<Value>, Erro> {
    Ok(Json(eu.sessao.descrever(&estado).await?))
}

#[derive(Deserialize)]
pub struct Confirmacao {
    senha: String,
}

pub async fn confirmar(
    State(estado): State<Arc<Estado>>,
    cabecalhos: HeaderMap,
    eu: Autenticado,
    Corpo(c): Corpo<Confirmacao>,
) -> Result<StatusCode, Erro> {
    let s = &eu.sessao;
    let c = Credenciais {
        login: s.login.clone(),
        senha: c.senha,
    };
    if !c.plausiveis() {
        return Err(Erro::NaoAutenticado);
    }
    let chaves = tentar(&estado, &cabecalhos, &c.login)?;
    let confere = match (&s.fonte, &estado.cfg.diretorio) {
        (Fonte::Ldap(_), Some(diretorio)) => {
            let provedor = LdapAuthProvider(diretorio.as_ref());
            provedor.confere(&estado, s, c.senha).await
        }
        (Fonte::Ldap(_), None) => Ok(false),
        _ => LocalAuthProvider.confere(&estado, s, c.senha).await,
    };
    let confere = match confere {
        Err(e @ Erro::Indisponivel(_)) => {
            acertou(&estado, chaves);
            return Err(e);
        }
        r => r?,
    };
    if !confere {
        return Err(falhou(&estado, &cabecalhos, &c.login).await?);
    }
    acertou(&estado, chaves);
    if let Some(s) = estado.sessoes.lock().unwrap().get_mut(&eu.token) {
        s.confirmado_ate = Some(Instant::now() + CONFIRMACAO);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Troca {
    atual: String,
    nova: String,
}

/// Troca a senha da conta local e encerra as outras sessões dela. A atual não tem tamanho mínimo:
/// a que está no arquivo pode ser provisória.
pub async fn trocar_senha(
    State(estado): State<Arc<Estado>>,
    cabecalhos: HeaderMap,
    eu: Autenticado,
    Corpo(t): Corpo<Troca>,
) -> Result<StatusCode, Erro> {
    if matches!(eu.sessao.fonte, Fonte::Ldap(_)) {
        return Err(Erro::Invalido("a senha desta conta se troca no AD"));
    }
    // A emergência amarra a troca ao arquivo; as outras contas locais guardam só o hash.
    let conta = match estado.cfg.local.as_ref() {
        Some(conta) if eu.sessao.emergencia => Some(conta),
        _ if eu.sessao.emergencia => return Err(Erro::NaoAutenticado),
        _ => None,
    };
    if t.nova.chars().count() < 12 || t.nova.len() > 1024 {
        return Err(Erro::Campo("nova", "use pelo menos 12 caracteres"));
    }
    if t.nova == t.atual {
        return Err(Erro::Campo("nova", "a nova precisa ser diferente da atual"));
    }
    // 422 e não 401: para o navegador, 401 é sessão vencida.
    let errada = Erro::Campo("atual", "a senha atual não confere");
    if t.atual.is_empty() || t.atual.len() > 1024 {
        return Err(errada);
    }
    let chaves = tentar(&estado, &cabecalhos, &eu.sessao.login)?;
    let anterior = match conta {
        Some(conta) => hash_vigente(&estado, conta).await?,
        None => hash_da_conta(&estado, eu.sessao.usuario).await?,
    };
    if !conferir_hash(t.atual, anterior.clone()).await? {
        falhou(&estado, &cabecalhos, &eu.sessao.login).await?;
        return Err(errada);
    }
    acertou(&estado, chaves);

    let novo = tokio::task::spawn_blocking(move || hash_senha(&t.nova))
        .await
        .map_err(|e| Erro::Interno(e.to_string()))?
        .map_err(Erro::Interno)?;
    let mut tx = estado.cfg.pool.begin().await?;
    crate::fila::exclusiva(&mut tx).await?;
    crate::fila::definir_ator(&mut tx, eu.sessao.usuario).await?;
    // Só grava por cima da senha que acabou de ser conferida: duas trocas juntas não passam as duas.
    let gravar = match conta {
        Some(conta) => sqlx::query(
            "INSERT INTO senha_local AS s (arquivo, hash) VALUES (sha256(convert_to($1, 'UTF8')), $2)
             ON CONFLICT (unica) DO UPDATE
             SET arquivo = excluded.arquivo, hash = excluded.hash, trocada_em = now()
             WHERE s.arquivo <> excluded.arquivo OR s.hash = $3",
        )
        .bind(impressao(conta))
        .bind(novo)
        .bind(anterior),
        None => sqlx::query(
            "UPDATE senhas_contas SET hash = $2, vence_em = NULL, trocada_em = now()
             WHERE usuario_id = $1 AND hash = $3 AND (vence_em IS NULL OR vence_em > now())",
        )
        .bind(eu.sessao.usuario)
        .bind(novo)
        .bind(anterior),
    };
    let gravadas = gravar.execute(&mut *tx).await?.rows_affected();
    if gravadas == 0 {
        return Err(errada);
    }
    sqlx::query("SELECT auditar($1, 'senha.trocada', 'usuario:' || $1)")
        .bind(eu.sessao.usuario)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    estado
        .sessoes
        .lock()
        .unwrap()
        .retain(|token, s| s.usuario != eu.sessao.usuario || *token == eu.token);
    Ok(StatusCode::NO_CONTENT)
}

pub async fn sair(State(estado): State<Arc<Estado>>, eu: Autenticado) -> Response {
    estado.sessoes.lock().unwrap().remove(&eu.token);
    let (nome, seguro) = cookie(&estado);
    let cookie = format!("{nome}=; Path=/; HttpOnly{seguro}; SameSite=Strict; Max-Age=0");
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
}

/// As sessões abertas da própria pessoa.
pub async fn sessoes(State(estado): State<Arc<Estado>>, eu: Autenticado) -> Json<Value> {
    let mapa = estado.sessoes.lock().unwrap();
    let agora = Instant::now();
    let mut minhas: Vec<&Sessao> = mapa
        .values()
        .filter(|s| s.usuario == eu.sessao.usuario && agora < s.expira)
        .collect();
    minhas.sort_by_key(|s| std::cmp::Reverse(s.usado));
    let itens: Vec<Value> = minhas
        .iter()
        .map(|s| {
            json!({ "id": s.id, "aparelho": s.aparelho, "entrou": s.entrou, "usado": s.usado,
                    "esta": s.id == eu.sessao.id })
        })
        .collect();
    Json(json!({ "itens": itens }))
}

async fn encerrar_onde(
    estado: &Estado,
    eu: &Autenticado,
    sai: impl Fn(&Sessao) -> bool,
) -> Result<StatusCode, Erro> {
    let antes;
    let depois;
    {
        let mut mapa = estado.sessoes.lock().unwrap();
        antes = mapa.len();
        mapa.retain(|_, s| s.usuario != eu.sessao.usuario || !sai(s));
        depois = mapa.len();
    }
    if antes == depois {
        return Ok(StatusCode::NOT_FOUND);
    }
    let quantas = json!({ "quantas": antes - depois });
    auditar(estado, Some(eu.sessao.usuario), "sessao.encerrada", quantas).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn encerrar_outras(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
) -> Result<StatusCode, Erro> {
    let status = encerrar_onde(&estado, &eu, |s| s.id != eu.sessao.id).await?;
    // Sem outra para encerrar não é erro.
    Ok(if status == StatusCode::NOT_FOUND {
        StatusCode::NO_CONTENT
    } else {
        status
    })
}

pub async fn encerrar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<String>,
) -> Result<StatusCode, Erro> {
    encerrar_onde(&estado, &eu, |s| s.id == id).await
}
