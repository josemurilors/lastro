//! Sessões em memória, CSRF, limite de tentativas e entrada.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use axum::{
    Json,
    extract::{FromRequestParts, State},
    http::{HeaderMap, Method, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    acesso::Visao,
    erro::{Corpo, Erro, codigo},
    estado::{ContaLocal, Estado},
    ldap::{ErroAd, Pessoa},
};

const COOKIE: &str = "__Host-sessao";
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
    /// Identificador do AD. Ausente não diz nada sobre o que a pessoa pode.
    pub guid: Option<String>,
    /// A conta de `infra/conta-local.sh`: a única que vê tudo sem permissão dada.
    pub emergencia: bool,
    pub grupos: Vec<String>,
    pub csrf: String,
    expira: Instant,
    confirmado_ate: Option<Instant>,
}

fn contem(grupos: &[String], grupo: &str) -> bool {
    !grupo.is_empty()
        && grupos
            .iter()
            .any(|g| g.to_lowercase() == grupo.to_lowercase())
}

impl Sessao {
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
        Ok(json!({
            "id": self.usuario,
            "emergencia": self.emergencia,
            "login": self.login,
            "nome": self.nome,
            "tipo": if self.guid.is_none() { "local" } else { "pessoa" },
            "grupos": grupos,
            "admin": v.administrador,
            "poderes": v.poderes,
            "provisoria": provisoria,
            "senha_refeita_por": refeita_por,
            "csrf": self.csrf,
        }))
    }
}

fn aleatorio() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("gerador do sistema");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn token_do_cookie(cabecalhos: &HeaderMap) -> Option<String> {
    cabecalhos
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|par| {
            par.trim()
                .strip_prefix(COOKIE)?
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
        let token = token_do_cookie(&partes.headers).ok_or(Erro::NaoAutenticado)?;
        let sessao = estado.sessoes.lock().unwrap().get(&token).cloned();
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
fn tentar(estado: &Estado, cabecalhos: &HeaderMap, login: &str) -> Result<[String; 2], Erro> {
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

fn acertou(estado: &Estado, chaves: [String; 2]) {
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

async fn conferir_hash(senha: String, hash: String) -> Result<bool, Erro> {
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

/// Hash que vale agora: o trocado pelo painel, se foi sobre o arquivo atual, senão o do arquivo.
/// Erro do banco sobe: cair para o arquivo ressuscitaria a senha antiga.
async fn hash_vigente(estado: &Estado, conta: &ContaLocal) -> Result<String, Erro> {
    let trocado: Option<String> = sqlx::query_scalar(
        "SELECT hash FROM senha_local WHERE arquivo = sha256(convert_to($1, 'UTF8'))",
    )
    .bind(impressao(conta))
    .fetch_optional(&estado.cfg.pool)
    .await?;
    Ok(trocado.unwrap_or_else(|| conta.hash.clone()))
}

async fn hash_da_conta(estado: &Estado, usuario: i64) -> Result<String, Erro> {
    let hash = sqlx::query_scalar("SELECT hash FROM senhas_contas WHERE usuario_id = $1")
        .bind(usuario)
        .fetch_one(&estado.cfg.pool)
        .await?;
    Ok(hash)
}

#[derive(Deserialize)]
pub struct Credenciais {
    login: String,
    senha: String,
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

/// Como a pessoa entrou.
enum Origem {
    Local { emergencia: bool },
    Ad { guid: String, grupos: Vec<String> },
}

async fn abrir(
    estado: &Estado,
    cabecalhos: &HeaderMap,
    usuario: i64,
    login: String,
    nome: String,
    origem: Origem,
    // Conta local: o hash que acabou de conferir.
    conferido: Option<&str>,
) -> Result<Response, Erro> {
    let (guid, grupos, emergencia) = match origem {
        Origem::Local { emergencia } => (None, Vec::new(), emergencia),
        Origem::Ad { guid, grupos } => (Some(guid), grupos, false),
    };
    let token = aleatorio();
    let sessao = Sessao {
        usuario,
        login,
        nome,
        guid,
        emergencia,
        grupos,
        csrf: aleatorio(),
        expira: Instant::now() + DURACAO,
        confirmado_ate: None,
    };
    let corpo = sessao.descrever(estado).await?;
    let anterior = token_do_cookie(cabecalhos);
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
    let cookie = format!("{COOKIE}={token}; Path=/; HttpOnly; Secure; SameSite=Strict");
    Ok(([(header::SET_COOKIE, cookie)], Json(corpo)).into_response())
}

async fn gravar_pessoa(estado: &Estado, p: &Pessoa) -> Result<(i64, bool), sqlx::Error> {
    let mut tx = estado.cfg.pool.begin().await?;
    crate::fila::entre_mudancas(&mut tx).await?;
    let gravada = sqlx::query_as(
        "INSERT INTO usuarios (guid_ad, login, nome, tipo, grupos_ad, conferido_em)
         VALUES ($1::uuid, $2, $3, 'pessoa', $4::uuid[], now())
         ON CONFLICT (guid_ad) DO UPDATE
         SET login = excluded.login, nome = excluded.nome, grupos_ad = excluded.grupos_ad,
             conferido_em = excluded.conferido_em
         RETURNING id, ativo",
    )
    .bind(&p.guid)
    .bind(&p.login)
    .bind(&p.nome)
    .bind(&p.grupos_guid)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(gravada)
}

pub async fn entrar(
    State(estado): State<Arc<Estado>>,
    cabecalhos: HeaderMap,
    Corpo(c): Corpo<Credenciais>,
) -> Result<Response, Erro> {
    let Some(diretorio) = &estado.cfg.diretorio else {
        return Err(Erro::NaoAutenticado);
    };
    if !c.plausiveis() {
        return Err(Erro::NaoAutenticado);
    }
    let chaves = tentar(&estado, &cabecalhos, &c.login)?;
    let pessoa = match diretorio.autenticar(&c.login, &c.senha).await {
        Ok(p) if contem(&p.grupos, &estado.cfg.grupo_acesso) => p,
        Ok(_) | Err(ErroAd::Credenciais) => {
            return Err(falhou(&estado, &cabecalhos, &c.login).await?);
        }
        Err(ErroAd::Indisponivel(motivo)) => {
            acertou(&estado, chaves); // queda do AD não conta contra quem tenta
            eprintln!("AD indisponível: {motivo}");
            return Err(Erro::Indisponivel("AD fora do ar"));
        }
    };
    acertou(&estado, chaves);
    let (id, ativo) = match gravar_pessoa(&estado, &pessoa).await {
        // Login reaproveitado por outra pessoa antes da sincronia: sincroniza e tenta de novo.
        Err(e) if codigo(&e).as_deref() == Some("23505") => {
            crate::sincronia::sincronizar(&estado)
                .await
                .map_err(Erro::Interno)?;
            gravar_pessoa(&estado, &pessoa).await?
        }
        r => r?,
    };
    if !ativo {
        crate::fila::definir_ativo(&estado.cfg.pool, id, true, "entrou pelo AD").await?;
    }
    auditar(&estado, Some(id), "sessao.entrou", json!({})).await?;
    let origem = Origem::Ad {
        guid: pessoa.guid,
        grupos: pessoa.grupos,
    };
    abrir(
        &estado,
        &cabecalhos,
        id,
        pessoa.login,
        pessoa.nome,
        origem,
        None,
    )
    .await
}

pub async fn entrar_local(
    State(estado): State<Arc<Estado>>,
    cabecalhos: HeaderMap,
    Corpo(c): Corpo<Credenciais>,
) -> Result<Response, Erro> {
    if !c.plausiveis() {
        return Err(Erro::NaoAutenticado);
    }
    let chaves = tentar(&estado, &cabecalhos, &c.login)?;
    let emergencia = estado
        .cfg
        .local
        .as_ref()
        .filter(|conta| c.login.eq_ignore_ascii_case(&conta.login));
    let comum: Option<(i64, String, String, String)> = match emergencia {
        Some(_) => None,
        None => sqlx::query_as(
            "SELECT u.id, u.login, u.nome, s.hash FROM usuarios u JOIN senhas_contas s ON s.usuario_id = u.id
             WHERE u.tipo = 'local' AND NOT u.emergencia AND u.ativo AND lower(u.login) = lower($1)
               AND (s.vence_em IS NULL OR s.vence_em > now())",
        )
        .bind(&c.login)
        .fetch_optional(&estado.cfg.pool)
        .await?,
    };
    // Sempre há um hash para conferir, para o tempo de resposta não dizer se o login existe.
    let hash = match (emergencia, &comum, &estado.cfg.local) {
        (Some(conta), ..) => hash_vigente(&estado, conta).await?,
        (None, Some(u), _) => u.3.clone(),
        (None, None, Some(conta)) => conta.hash.clone(),
        (None, None, None) => return Err(falhou(&estado, &cabecalhos, &c.login).await?),
    };
    let senha_certa = conferir_hash(c.senha, hash.clone()).await?;
    let quem = match (emergencia, comum) {
        (Some(conta), _) if senha_certa => {
            let id = usuario_local(&estado, &conta.login).await?;
            (id, conta.login.clone(), conta.login.clone(), true)
        }
        (None, Some((id, login, nome, _))) if senha_certa => (id, login, nome, false),
        _ => return Err(falhou(&estado, &cabecalhos, &c.login).await?),
    };
    let (id, login, nome, emergencia) = quem;
    acertou(&estado, chaves);
    let detalhes = json!({ "alerta": emergencia });
    auditar(&estado, Some(id), "sessao.local", detalhes).await?;
    let origem = Origem::Local { emergencia };
    abrir(&estado, &cabecalhos, id, login, nome, origem, Some(&hash)).await
}

/// Cria ou atualiza o usuário da conta local; desativada não entra.
async fn usuario_local(estado: &Estado, login: &str) -> Result<i64, Erro> {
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
        guid: None,
        emergencia: true,
        grupos: Vec::new(),
        csrf: String::new(),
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
    let confere = match (&s.guid, &estado.cfg.local, &estado.cfg.diretorio) {
        (None, Some(conta), _) if s.emergencia => {
            conferir_hash(c.senha, hash_vigente(&estado, conta).await?).await?
        }
        (None, ..) if !s.emergencia => {
            conferir_hash(c.senha, hash_da_conta(&estado, s.usuario).await?).await?
        }
        (Some(guid), _, Some(diretorio)) => match diretorio.autenticar(&c.login, &c.senha).await {
            Ok(p) => &p.guid == guid,
            Err(ErroAd::Credenciais) => false,
            Err(ErroAd::Indisponivel(motivo)) => {
                acertou(&estado, chaves);
                eprintln!("AD indisponível: {motivo}");
                return Err(Erro::Indisponivel("AD fora do ar"));
            }
        },
        _ => false,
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
    if eu.sessao.guid.is_some() {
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
    let cookie = format!("{COOKIE}=; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age=0");
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
}
