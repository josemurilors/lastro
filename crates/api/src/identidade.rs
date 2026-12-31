//! Quem entra e como (docs/identidade.md). Só este módulo, `sessao.rs` e `ldap.rs` conhecem
//! senha e AD; o resto do sistema recebe a sessão e a `Visao`.

use std::{
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, header},
    response::Response,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    acesso::Visao,
    erro::{Corpo, Erro, codigo},
    estado::Estado,
    ldap::{Diretorio, ErroAd, Pessoa},
    sessao::{self, Autenticado, Credenciais, Sessao},
};

/// `AUTH_MODE`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Modo {
    /// Contas locais.
    Local,
    /// Pessoas do AD, mais a conta de emergência.
    Ldap,
    /// Contas locais e AD.
    Both,
    /// Sem senha para entrar; só neste computador.
    Aberto,
}

impl Modo {
    /// Sem valor, quem já tem AD continua como `both`. O segundo item é o aviso para o log.
    pub fn ler(valor: &str, tem_ad: bool) -> Result<(Modo, Option<&'static str>), String> {
        let modo = match valor {
            "" if tem_ad => {
                return Ok((
                    Modo::Both,
                    Some("AUTH_MODE ausente com LDAP_URL: valendo `both`"),
                ));
            }
            "" | "local" => Modo::Local,
            "ldap" => Modo::Ldap,
            "both" => Modo::Both,
            "none" => Modo::Aberto,
            outro => {
                return Err(format!(
                    "AUTH_MODE={outro} desconhecido: use local, ldap, both ou none"
                ));
            }
        };
        let aviso = (tem_ad && matches!(modo, Modo::Local | Modo::Aberto))
            .then_some("LDAP_URL ignorado: AUTH_MODE não liga o AD");
        Ok((modo, aviso))
    }

    pub fn usa_ad(self) -> bool {
        matches!(self, Modo::Ldap | Modo::Both)
    }
}

/// Onde a instalação atende. Vem das mesmas variáveis que o Compose e o Caddy usam.
#[derive(Debug)]
pub struct Endereco {
    pub host: String,
    pub tls: bool,
    /// Só este computador alcança.
    pub loopback: bool,
}

impl Endereco {
    /// Recusa `none` e HTTP sem TLS fora de loopback. VPN não é loopback.
    pub fn ler(bind: &str, host: &str, tls: &str, modo: Modo) -> Result<Endereco, String> {
        let host = host.to_ascii_lowercase();
        let loopback = matches!(bind, "127.0.0.1" | "::1" | "[::1]")
            && (host == "localhost" || host.ends_with(".localhost"));
        let tls = match tls {
            "" | "sim" => true,
            "nao" => false,
            outro => return Err(format!("LASTRO_TLS={outro}: use sim ou nao")),
        };
        let exige = "ENDERECO_BIND=127.0.0.1 (ou ::1) e LASTRO_HOST=localhost (ou *.localhost)";
        if !loopback && !tls {
            return Err(format!("LASTRO_TLS=nao só vale com {exige}"));
        }
        if !loopback && modo == Modo::Aberto {
            return Err(format!("AUTH_MODE=none só vale com {exige}"));
        }
        Ok(Endereco {
            host,
            tls,
            loopback,
        })
    }

    /// Para as rotas que abrem sessão sem senha: o pedido veio do nosso endereço, pela nossa página.
    pub fn exigir_mesma_origem(&self, cabecalhos: &HeaderMap) -> Result<(), Erro> {
        let texto = |n| cabecalhos.get(n).and_then(|v| v.to_str().ok());
        let pedido = texto(header::HOST).ok_or(Erro::Proibido)?;
        let sem_porta = pedido
            .rsplit_once(':')
            .filter(|(_, porta)| porta.bytes().all(|b| b.is_ascii_digit()))
            .map_or(pedido, |(h, _)| h);
        let esquema = if self.tls { "https" } else { "http" };
        let nosso = sem_porta.eq_ignore_ascii_case(&self.host)
            && texto(header::ORIGIN).is_none_or(|o| o == format!("{esquema}://{pedido}"));
        nosso.then_some(()).ok_or(Erro::Proibido)
    }
}

/// Como a pessoa entrou.
#[derive(Clone, Debug, PartialEq)]
pub enum Fonte {
    Local,
    /// Leva o identificador do AD, para reconferir a senha.
    Ldap(String),
    /// `AUTH_MODE=none`: ninguém digitou senha.
    Aberto,
    /// `Authorization: Bearer`.
    Token,
}

impl Fonte {
    pub fn nome(&self) -> &'static str {
        match self {
            Fonte::Local => "local",
            Fonte::Ldap(_) => "ldap",
            Fonte::Aberto => "aberto",
            Fonte::Token => "token",
        }
    }
}

/// O que toda forma de entrar entrega; daqui em diante não importa de onde veio.
pub struct Identidade {
    pub usuario: i64,
    pub login: String,
    pub nome: String,
    pub fonte: Fonte,
    pub emergencia: bool,
    pub grupos: Vec<String>,
    /// Conta local: o hash que acabou de conferir.
    pub conferido: Option<String>,
}

/// Forma de entrar por senha.
pub trait AuthProvider {
    /// `NaoAutenticado` quando usuário ou senha não conferem.
    fn autenticar(
        &self,
        estado: &Estado,
        c: Credenciais,
    ) -> impl Future<Output = Result<Identidade, Erro>> + Send;

    /// A senha de quem já entrou, antes de mostrar segredo ou mudar permissão.
    fn confere(
        &self,
        estado: &Estado,
        sessao: &Sessao,
        senha: String,
    ) -> impl Future<Output = Result<bool, Erro>> + Send;
}

/// Contas locais e a de emergência.
pub struct LocalAuthProvider;

impl AuthProvider for LocalAuthProvider {
    async fn autenticar(&self, estado: &Estado, c: Credenciais) -> Result<Identidade, Erro> {
        let emergencia = estado
            .cfg
            .local
            .as_ref()
            .filter(|conta| c.login.eq_ignore_ascii_case(&conta.login));
        // Com `ldap`, das locais só a emergência entra.
        let comum: Option<(i64, String, String, String)> = if emergencia.is_some()
            || estado.cfg.modo == Modo::Ldap
        {
            None
        } else {
            sqlx::query_as(
                    "SELECT u.id, u.login, u.nome, s.hash FROM usuarios u
                     JOIN senhas_contas s ON s.usuario_id = u.id
                     WHERE u.tipo = 'local' AND NOT u.emergencia AND u.ativo AND lower(u.login) = lower($1)
                       AND (s.vence_em IS NULL OR s.vence_em > now())",
                )
                .bind(&c.login)
                .fetch_optional(&estado.cfg.pool)
                .await?
        };
        // Sempre há um hash para conferir, para o tempo de resposta não dizer se o login existe.
        let hash = match (emergencia, &comum, &estado.cfg.local) {
            (Some(conta), ..) => sessao::hash_vigente(estado, conta).await?,
            (None, Some(u), _) => u.3.clone(),
            (None, None, Some(conta)) => conta.hash.clone(),
            (None, None, None) => sessao::hash_de_ninguem().to_string(),
        };
        let certa = sessao::conferir_hash(c.senha, hash.clone()).await?;
        let (usuario, login, nome, emergencia) = match (emergencia, comum) {
            (Some(conta), _) if certa => {
                let id = sessao::usuario_local(estado, &conta.login).await?;
                (id, conta.login.clone(), conta.login.clone(), true)
            }
            (None, Some((id, login, nome, _))) if certa => (id, login, nome, false),
            _ => return Err(Erro::NaoAutenticado),
        };
        Ok(Identidade {
            usuario,
            login,
            nome,
            fonte: Fonte::Local,
            emergencia,
            grupos: Vec::new(),
            conferido: Some(hash),
        })
    }

    async fn confere(&self, estado: &Estado, s: &Sessao, senha: String) -> Result<bool, Erro> {
        let hash = match &estado.cfg.local {
            Some(conta) if s.emergencia => sessao::hash_vigente(estado, conta).await?,
            _ if s.emergencia => return Ok(false),
            _ => sessao::hash_da_conta(estado, s.usuario).await?,
        };
        sessao::conferir_hash(senha, hash).await
    }
}

/// Pessoas do AD, do grupo de acesso.
pub struct LdapAuthProvider<'a>(pub &'a dyn Diretorio);

fn fora(motivo: String) -> Erro {
    eprintln!("AD indisponível: {motivo}");
    Erro::Indisponivel("AD fora do ar")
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

impl AuthProvider for LdapAuthProvider<'_> {
    async fn autenticar(&self, estado: &Estado, c: Credenciais) -> Result<Identidade, Erro> {
        let pessoa = match self.0.autenticar(&c.login, &c.senha).await {
            Ok(p) if sessao::contem(&p.grupos, &estado.cfg.grupo_acesso) => p,
            Ok(_) | Err(ErroAd::Credenciais) => return Err(Erro::NaoAutenticado),
            Err(ErroAd::Indisponivel(motivo)) => return Err(fora(motivo)),
        };
        let (id, ativo) = match gravar_pessoa(estado, &pessoa).await {
            // Login reaproveitado por outra pessoa antes da sincronia: sincroniza e tenta de novo.
            Err(e) if codigo(&e).as_deref() == Some("23505") => {
                crate::sincronia::sincronizar(estado)
                    .await
                    .map_err(Erro::Interno)?;
                gravar_pessoa(estado, &pessoa).await?
            }
            r => r?,
        };
        if !ativo {
            crate::fila::definir_ativo(&estado.cfg.pool, id, true, "entrou pelo AD").await?;
        }
        Ok(Identidade {
            usuario: id,
            login: pessoa.login,
            nome: pessoa.nome,
            fonte: Fonte::Ldap(pessoa.guid),
            emergencia: false,
            grupos: pessoa.grupos,
            conferido: None,
        })
    }

    async fn confere(&self, _: &Estado, s: &Sessao, senha: String) -> Result<bool, Erro> {
        match self.0.autenticar(&s.login, &senha).await {
            Ok(p) => Ok(s.fonte == Fonte::Ldap(p.guid)),
            Err(ErroAd::Credenciais) => Ok(false),
            Err(ErroAd::Indisponivel(motivo)) => Err(fora(motivo)),
        }
    }
}

const POR_MINUTO: usize = 300;

/// Conta mais um dentro da janela; `false` se já estava no limite.
fn cabe(mapa: &Mutex<HashMap<i64, Vec<Instant>>>, chave: i64, janela: u64, limite: usize) -> bool {
    let mut mapa = mapa.lock().unwrap();
    let lista = mapa.entry(chave).or_default();
    lista.retain(|t| t.elapsed() < Duration::from_secs(janela));
    let cabe = lista.len() < limite;
    if cabe {
        lista.push(Instant::now());
    }
    cabe
}

/// Tokens de pessoa e de IA. Confere a cada pedido: revogado, vencido ou conta parada é 401.
pub struct ApiTokenProvider;

impl ApiTokenProvider {
    pub async fn autenticar(
        &self,
        estado: &Estado,
        token: &str,
        metodo: &str,
        rota: &str,
    ) -> Result<Sessao, Erro> {
        #[derive(sqlx::FromRow)]
        struct Achado {
            id: i64,
            escopos: Vec<String>,
            usuario: i64,
            login: String,
            nome: String,
            tipo: String,
            emergencia: bool,
        }
        // Pessoa do AD só com a conferência em dia.
        let a: Achado = sqlx::query_as(
            "UPDATE tokens t SET usado_em = now() FROM usuarios u
             WHERE t.hash = $1 AND u.id = t.usuario_id AND u.ativo AND t.revogado_em IS NULL
               AND t.expira_em > now() AND (u.tipo <> 'pessoa' OR ad_fresco(u))
             RETURNING t.id, t.escopos, u.id AS usuario, u.login, u.nome, u.tipo,
                       u.emergencia",
        )
        .bind(crate::tokens::hash_do_token(token))
        .fetch_optional(&estado.cfg.pool)
        .await?
        .ok_or(Erro::NaoAutenticado)?;
        // O modo de entrada vale para o token como para a senha.
        let entra = match a.tipo.as_str() {
            "pessoa" => estado.cfg.modo.usa_ad(),
            "local" if a.emergencia => estado.cfg.local.is_some(),
            "local" => estado.cfg.modo != Modo::Ldap,
            _ => true,
        };
        if !entra {
            return Err(Erro::NaoAutenticado);
        }
        if !cabe(&estado.pedidos, a.id, 60, POR_MINUTO) {
            return Err(Erro::Limite);
        }
        let ia = a.tipo == "ia";
        if !permitida(metodo, rota, ia) {
            return Err(Erro::Proibido);
        }
        if metodo != "GET" && ia && rota != "/memoria/lembrar" {
            let limite: i32 =
                sqlx::query_scalar("SELECT limite_escritas FROM agentes WHERE usuario_id = $1")
                    .bind(a.usuario)
                    .fetch_one(&estado.cfg.pool)
                    .await?;
            if !cabe(&estado.escritas, a.usuario, 3600, limite as usize) {
                return Err(Erro::Limite);
            }
        }
        let escopos = (!ia).then_some(a.escopos);
        Ok(Sessao::de_token(
            a.id,
            a.usuario,
            a.login,
            a.nome,
            a.emergencia,
            escopos,
        ))
    }
}

/// O que um token alcança; o resto é 403. Organizar grupos e canais, e guardar, é só da IA.
fn permitida(metodo: &str, rota: &str, ia: bool) -> bool {
    match (metodo, rota) {
        (
            "GET",
            "/documentos"
            | "/documentos/{id}"
            | "/documentos/{id}/revisoes"
            | "/documentos/{id}/revisoes/{numero}"
            | "/documentos/{id}/diff"
            | "/canais"
            | "/canais/{id}/informacoes"
            | "/anexos/{id}"
            | "/feed"
            | "/memoria/mapa"
            | "/memoria/abrir",
        )
        | ("POST", "/documentos" | "/documentos/{id}/revisoes" | "/documentos/{id}/restaurar")
        | ("PUT", "/documentos/{id}/arquivado")
        // POST, mas é leitura.
        | ("POST", "/memoria/lembrar") => true,
        ("POST", "/categorias" | "/canais" | "/memoria/guardar")
        | ("PUT", "/categorias/{id}" | "/canais/{id}") => ia,
        ("GET", "/exportar") => !ia,
        _ => false,
    }
}

/// `true` enquanto a instalação não tem conta nenhuma. Com AD ou `conta_local`, a entrada já existe.
pub async fn primeiro_acesso_aberto(estado: &Estado) -> Result<bool, Erro> {
    if estado.cfg.modo.usa_ad() || estado.cfg.local.is_some() {
        return Ok(false);
    }
    let vazio = sqlx::query_scalar("SELECT NOT EXISTS (SELECT FROM usuarios)")
        .fetch_one(&estado.cfg.pool)
        .await?;
    Ok(vazio)
}

/// Público: a tela de entrada precisa saber o que mostrar. Só booleanos.
pub async fn config(State(estado): State<Arc<Estado>>) -> Result<Json<Value>, Erro> {
    let primeiro = primeiro_acesso_aberto(&estado).await?;
    Ok(Json(json!({
        "ad": estado.cfg.diretorio.is_some(),
        "cofre": estado.cfg.cofre.disponivel().await.is_ok(),
        "aberto": estado.cfg.modo == Modo::Aberto,
        "primeiro_acesso": primeiro,
        "codigo": primeiro && estado.cfg.codigo.is_some(),
    })))
}

#[derive(Deserialize)]
pub struct PrimeiroAcesso {
    nome: String,
    login: String,
    senha: String,
    #[serde(default)]
    codigo: String,
}

/// Cria a primeira conta, já Administrador, e entra. Depois dela a rota é 404 para sempre.
pub async fn primeiro_acesso(
    State(estado): State<Arc<Estado>>,
    cabecalhos: HeaderMap,
    Corpo(p): Corpo<PrimeiroAcesso>,
) -> Result<Response, Erro> {
    if !primeiro_acesso_aberto(&estado).await? {
        return Err(Erro::NaoEncontrado);
    }
    estado.cfg.endereco.exigir_mesma_origem(&cabecalhos)?;
    if let Some(esperado) = &estado.cfg.codigo {
        let chaves = sessao::tentar(&estado, &cabecalhos, "codigo de instalacao")?;
        if p.codigo.trim() != esperado {
            return Err(Erro::Campo(
                "codigo",
                "o código não confere: veja em docker compose logs api",
            ));
        }
        sessao::acertou(&estado, chaves);
    }
    let (login, nome) = (p.login.trim().to_string(), p.nome.trim().to_string());
    if login.is_empty() || login.len() > 128 {
        return Err(Erro::Campo("login", "usuário vazio ou longo demais"));
    }
    if nome.is_empty() || nome.len() > 100 {
        return Err(Erro::Campo("nome", "nome vazio ou longo demais"));
    }
    // Ainda não há senha cadastrada nem pessoa a auditar: só o formato.
    for (campo, texto) in [("login", &login), ("nome", &nome)] {
        if crate::documentos::tem_chave(texto).await? {
            return Err(Erro::PareceChave(campo));
        }
    }
    if p.senha.chars().count() < 12 || p.senha.len() > 1024 {
        return Err(Erro::Campo("senha", "use pelo menos 12 caracteres"));
    }
    let senha = p.senha;
    let hash = tokio::task::spawn_blocking(move || sessao::hash_senha(&senha))
        .await
        .map_err(|e| Erro::Interno(e.to_string()))?
        .map_err(Erro::Interno)?;

    let mut tx = estado.cfg.pool.begin().await?;
    // A fila das permissões: dois pedidos ao mesmo tempo criam uma conta só.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('permissoes'))")
        .execute(&mut *tx)
        .await?;
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO usuarios (login, nome, tipo)
         SELECT $1, $2, 'local' WHERE NOT EXISTS (SELECT FROM usuarios) RETURNING id",
    )
    .bind(&login)
    .bind(&nome)
    .fetch_optional(&mut *tx)
    .await?;
    let id = id.ok_or(Erro::NaoEncontrado)?;
    sqlx::query("INSERT INTO senhas_contas (usuario_id, hash) VALUES ($1, $2)")
        .bind(id)
        .bind(&hash)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO atribuicoes (papel_id, usuario_id) SELECT id, $1 FROM papeis WHERE admin",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    // Sem emergência nem AD, alguém precisa gerenciar os grupos abertos que já vêm na instalação.
    sqlx::query(
        "INSERT INTO acessos (categoria_id, usuario_id, nivel)
         SELECT categoria_id, $1, 3 FROM acessos WHERE todos AND categoria_id IS NOT NULL",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("SELECT auditar($1, 'conta.criada', 'usuario:' || $1, $2)")
        .bind(id)
        .bind(json!({ "login": login }))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let quem = Identidade {
        usuario: id,
        login,
        nome,
        fonte: Fonte::Local,
        emergencia: false,
        grupos: Vec::new(),
        conferido: Some(hash),
    };
    sessao::auditar(
        &estado,
        Some(id),
        "sessao.local",
        json!({ "alerta": false }),
    )
    .await?;
    sessao::abrir(&estado, &cabecalhos, quem).await
}

/// Pessoas, sem a conta de emergência.
pub async fn usuarios(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
) -> Result<Json<Value>, Erro> {
    let v = Visao::de(&estado, &eu.sessao).await?;
    let itens: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(
            jsonb_build_object('id', u.id, 'nome', u.nome, 'login', u.login, 'ativo', u.ativo,
                               'tipo', u.tipo, 'desativado_em', u.desativado_em)
            || CASE WHEN $1 THEN jsonb_build_object('administrador', administrador(u.id))
               ELSE '{}' END
            || CASE WHEN $1 AND NOT u.ativo THEN jsonb_build_object('segredos_revelados', (
                 SELECT coalesce(jsonb_agg(DISTINCT jsonb_build_object('id', s.id, 'rotulo', s.rotulo)), '[]')
                 FROM auditoria a JOIN segredos s ON a.objeto = 'segredo:' || s.id
                 WHERE a.acao = 'segredo.revelado' AND a.ator_id = u.id AND s.id = ANY($2)))
               ELSE '{}' END
            ORDER BY u.nome), '[]')
         FROM usuarios u WHERE NOT u.emergencia AND NOT u.ia",
    )
    .bind(v.administrador || v.pode("pessoas"))
    .bind(&v.segredos)
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(Json(json!({ "itens": itens })))
}

/// Última conferência do AD que deu certo, para o estado do sistema.
pub async fn ad_conferido(pool: &sqlx::PgPool) -> Result<Value, Erro> {
    let quando = sqlx::query_scalar(
        "SELECT to_jsonb(max(conferido_em)) FROM usuarios WHERE tipo = 'pessoa'",
    )
    .fetch_one(pool)
    .await?;
    Ok(Option::<Value>::unwrap_or(quando, Value::Null))
}

/// `AUTH_MODE=none`: abre a sessão do Administrador local mais antigo ou, sem nenhum, a da
/// conta de emergência. A sessão não vem confirmada: mostrar senha continua pedindo a senha.
pub async fn abrir_sem_senha(
    State(estado): State<Arc<Estado>>,
    cabecalhos: HeaderMap,
) -> Result<Response, Erro> {
    if estado.cfg.modo != Modo::Aberto {
        return Err(Erro::NaoEncontrado);
    }
    estado.cfg.endereco.exigir_mesma_origem(&cabecalhos)?;
    let admin: Option<(i64, String, String)> = sqlx::query_as(
        "SELECT u.id, u.login, u.nome FROM usuarios u JOIN senhas_contas s ON s.usuario_id = u.id
         WHERE u.tipo = 'local' AND NOT u.emergencia AND u.ativo AND s.vence_em IS NULL
           AND administrador(u.id)
         ORDER BY u.id LIMIT 1",
    )
    .fetch_optional(&estado.cfg.pool)
    .await?;
    let (usuario, login, nome, emergencia) = match (admin, &estado.cfg.local) {
        (Some((id, login, nome)), _) => (id, login, nome, false),
        (None, Some(conta)) => {
            let id = sessao::usuario_local(&estado, &conta.login).await?;
            (id, conta.login.clone(), conta.login.clone(), true)
        }
        (None, None) => return Err(Erro::NaoAutenticado),
    };
    let detalhes = json!({ "alerta": emergencia, "aberto": true });
    sessao::auditar(&estado, Some(usuario), "sessao.local", detalhes).await?;
    let quem = Identidade {
        usuario,
        login,
        nome,
        fonte: Fonte::Aberto,
        emergencia,
        grupos: Vec::new(),
        conferido: None,
    };
    sessao::abrir(&estado, &cabecalhos, quem).await
}
