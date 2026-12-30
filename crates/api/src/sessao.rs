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
    /// `None` é a conta local.
    pub guid: Option<String>,
    pub grupos: Vec<String>,
    pub csrf: String,
    expira: Instant,
    confirmado_ate: Option<Instant>,
}

pub(crate) fn contem(grupos: &[String], grupo: &str) -> bool {
    !grupo.is_empty()
        && grupos
            .iter()
            .any(|g| g.to_lowercase() == grupo.to_lowercase())
}

impl Sessao {
    /// A conta local é a de emergência: passa em qualquer checagem de grupo.
    pub fn pertence(&self, grupo: &str) -> bool {
        self.guid.is_none() || contem(&self.grupos, grupo)
    }

    pub fn admin(&self, estado: &Estado) -> bool {
        self.pertence(&estado.cfg.grupo_admin)
    }

    pub fn confirmado(&self) -> bool {
        self.confirmado_ate.is_some_and(|ate| Instant::now() < ate)
    }

    fn descrever(&self, estado: &Estado) -> Value {
        json!({
            "login": self.login,
            "nome": self.nome,
            "tipo": if self.guid.is_none() { "local" } else { "pessoa" },
            "grupos": self.grupos,
            "admin": self.admin(estado),
            "csrf": self.csrf,
        })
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
        let ativo: bool = sqlx::query_scalar("SELECT ativo FROM usuarios WHERE id = $1")
            .bind(sessao.usuario)
            .fetch_one(&estado.cfg.pool)
            .await?;
        if !ativo {
            derrubar(estado, sessao.usuario);
            return Err(Erro::NaoAutenticado);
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

/// Conta a tentativa antes de conferir a senha, para pedidos simultâneos não passarem juntos.
/// Devolve as chaves para `acertou`.
fn tentar(estado: &Estado, cabecalhos: &HeaderMap, login: &str) -> Result<[String; 2], Erro> {
    // O Caddy acrescenta o endereço real no fim e descarta o que o cliente mandou.
    let endereco = cabecalhos
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok());
    let endereco = endereco
        .and_then(|v| v.rsplit(',').next())
        .unwrap_or("-")
        .trim()
        .to_string();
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
async fn falhou(estado: &Estado, login: &str) -> Result<Erro, Erro> {
    let conhecido: Option<i64> =
        sqlx::query_scalar("SELECT id FROM usuarios WHERE ativo AND lower(login) = lower($1)")
            .bind(login)
            .fetch_optional(&estado.cfg.pool)
            .await?;
    auditar(
        estado,
        conhecido,
        "sessao.falhou",
        json!({ "conhecido": conhecido.is_some() }),
    )
    .await?;
    Ok(Erro::NaoAutenticado)
}

fn abrir(
    estado: &Estado,
    cabecalhos: &HeaderMap,
    usuario: i64,
    login: String,
    nome: String,
    guid: Option<String>,
    grupos: Vec<String>,
) -> Response {
    let token = aleatorio();
    let sessao = Sessao {
        usuario,
        login,
        nome,
        guid,
        grupos,
        csrf: aleatorio(),
        expira: Instant::now() + DURACAO,
        confirmado_ate: None,
    };
    let corpo = sessao.descrever(estado);
    let mut sessoes = estado.sessoes.lock().unwrap();
    let agora = Instant::now();
    sessoes.retain(|_, s| agora < s.expira);
    if let Some(anterior) = token_do_cookie(cabecalhos) {
        sessoes.remove(&anterior);
    }
    sessoes.insert(token.clone(), sessao);
    let cookie = format!("{COOKIE}={token}; Path=/; HttpOnly; Secure; SameSite=Strict");
    ([(header::SET_COOKIE, cookie)], Json(corpo)).into_response()
}

async fn gravar_pessoa(estado: &Estado, p: &Pessoa) -> Result<(i64, bool), sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO usuarios (guid_ad, login, nome, tipo, administrador)
         VALUES ($1::uuid, $2, $3, 'pessoa', $4)
         ON CONFLICT (guid_ad) DO UPDATE
         SET login = excluded.login, nome = excluded.nome, administrador = excluded.administrador
         RETURNING id, ativo",
    )
    .bind(&p.guid)
    .bind(&p.login)
    .bind(&p.nome)
    .bind(contem(&p.grupos, &estado.cfg.grupo_admin))
    .fetch_one(&estado.cfg.pool)
    .await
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
        Ok(_) | Err(ErroAd::Credenciais) => return Err(falhou(&estado, &c.login).await?),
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
        sqlx::query("SELECT definir_usuario_ativo($1, true, 'entrou pelo AD')")
            .bind(id)
            .execute(&estado.cfg.pool)
            .await?;
    }
    auditar(&estado, Some(id), "sessao.entrou", json!({})).await?;
    Ok(abrir(
        &estado,
        &cabecalhos,
        id,
        pessoa.login,
        pessoa.nome,
        Some(pessoa.guid),
        pessoa.grupos,
    ))
}

pub async fn entrar_local(
    State(estado): State<Arc<Estado>>,
    cabecalhos: HeaderMap,
    Corpo(c): Corpo<Credenciais>,
) -> Result<Response, Erro> {
    let Some(conta) = &estado.cfg.local else {
        return Err(Erro::NaoAutenticado);
    };
    if !c.plausiveis() {
        return Err(Erro::NaoAutenticado);
    }
    let chaves = tentar(&estado, &cabecalhos, &c.login)?;
    // Confere o hash mesmo com login errado, para o tempo de resposta não mudar.
    let senha_certa = conferir_hash(c.senha, hash_vigente(&estado, conta).await?).await?;
    if !senha_certa || !c.login.eq_ignore_ascii_case(&conta.login) {
        return Err(falhou(&estado, &c.login).await?);
    }
    let id = usuario_local(&estado, &conta.login).await?;
    acertou(&estado, chaves);
    auditar(&estado, Some(id), "sessao.local", json!({ "alerta": true })).await?;
    let login = conta.login.clone();
    Ok(abrir(
        &estado,
        &cabecalhos,
        id,
        login.clone(),
        login,
        None,
        Vec::new(),
    ))
}

/// Cria ou atualiza o usuário da conta local; desativada não entra.
async fn usuario_local(estado: &Estado, login: &str) -> Result<i64, Erro> {
    let (id, ativo): (i64, bool) = sqlx::query_as(
        "INSERT INTO usuarios (login, nome, tipo) VALUES ($1, $1, 'local')
         ON CONFLICT (tipo) WHERE tipo = 'local' DO UPDATE SET login = excluded.login, nome = excluded.nome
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

pub async fn quem_sou(State(estado): State<Arc<Estado>>, eu: Autenticado) -> Json<Value> {
    Json(eu.sessao.descrever(&estado))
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
        (None, Some(conta), _) => {
            conferir_hash(c.senha, hash_vigente(&estado, conta).await?).await?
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
        return Err(falhou(&estado, &c.login).await?);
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
    let conta = estado.cfg.local.as_ref().ok_or(Erro::NaoAutenticado)?;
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
    let anterior = hash_vigente(&estado, conta).await?;
    if !conferir_hash(t.atual, anterior.clone()).await? {
        falhou(&estado, &eu.sessao.login).await?;
        return Err(errada);
    }
    acertou(&estado, chaves);

    let novo = tokio::task::spawn_blocking(move || hash_senha(&t.nova))
        .await
        .map_err(|e| Erro::Interno(e.to_string()))?
        .map_err(Erro::Interno)?;
    let mut tx = estado.cfg.pool.begin().await?;
    // Só grava por cima da senha que acabou de ser conferida: duas trocas juntas não passam as duas.
    let gravadas = sqlx::query(
        "INSERT INTO senha_local AS s (arquivo, hash) VALUES (sha256(convert_to($1, 'UTF8')), $2)
         ON CONFLICT (unica) DO UPDATE
         SET arquivo = excluded.arquivo, hash = excluded.hash, trocada_em = now()
         WHERE s.arquivo <> excluded.arquivo OR s.hash = $3",
    )
    .bind(impressao(conta))
    .bind(novo)
    .bind(anterior)
    .execute(&mut *tx)
    .await?
    .rows_affected();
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
