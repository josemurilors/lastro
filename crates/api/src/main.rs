//! `lastro servir` sobe o HTTP; `migrar` aplica as migrations como `lastro_dono`;
//! `conta-local <login>` imprime o conteúdo do arquivo `segredos/conta_local`;
//! `executor` roda os comandos aprovados nos servidores (ver docs/acesso-a-servidores.md);
//! `pacote` exporta e importa pastas de Markdown (ver `infra/pacote.sh`).

mod acesso;
mod anexos;
mod avisos;
mod canais;
mod consultas;
mod conversor;
mod documentos;
mod erro;
mod estado;
mod executor;
mod fila;
mod identidade;
mod importacoes;
mod ldap;
mod memoria;
mod origem;
mod pacote;
mod permissoes;
mod registros;
mod segredos;
mod sessao;
mod sincronia;
#[cfg(test)]
mod testes;
mod tokens;
mod vetores;

use std::{
    io::{BufRead, IsTerminal},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::Request,
    http::{HeaderValue, header},
    middleware::{Next, from_fn, map_response},
    response::{IntoResponse, Response},
    routing::get,
};
use lastro_vault::Cofre;
use sqlx::{
    Connection, PgConnection,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use tower_http::services::{ServeDir, ServeFile};

use crate::{
    erro::Erro,
    estado::{Config, ContaLocal, Estado},
    identidade::{Endereco, Modo},
    ldap::{ActiveDirectory, Diretorio},
};

type Falha = Box<dyn std::error::Error>;

/// Declara as rotas de `/api` e a lista delas, para a matriz de permissão falhar quando entrar
/// rota sem caso.
macro_rules! rotas {
    ($($caminho:literal => $($metodo:ident $funcao:path),+;)*) => {
        #[cfg(test)]
        pub const ROTAS: &[(&str, &str)] = &[$($((stringify!($metodo), $caminho)),+),*];

        fn rotas() -> Router<Arc<Estado>> {
            Router::new()$(.route($caminho, {
                let r = axum::routing::MethodRouter::new();
                $(let r = r.$metodo($funcao);)+
                r
            }))*
        }
    };
}

rotas! {
    "/config" => get identidade::config;
    "/primeiro-acesso" => post identidade::primeiro_acesso;
    "/sessao/aberta" => post identidade::abrir_sem_senha;
    "/sessao" => post sessao::entrar, get sessao::quem_sou, delete sessao::sair;
    "/sessao/local" => post sessao::entrar_local;
    "/sessao/confirmar" => post sessao::confirmar;
    "/sessao/senha" => post sessao::trocar_senha;
    "/sessoes" => get sessao::sessoes, delete sessao::encerrar_outras;
    "/sessoes/{id}" => delete sessao::encerrar;
    "/exportar" => get pacote::tudo::baixar;
    "/tokens" => get tokens::listar, post tokens::criar;
    "/tokens/{id}" => delete tokens::revogar;
    "/ia" => get tokens::ia;
    "/ia/chaves" => put tokens::mudar_chaves;
    "/ia/{id}" => put tokens::ajustar;
    "/ia/{id}/arquivar" => post tokens::arquivar;
    "/feed" => get consultas::feed;
    "/auditoria" => get registros::listar;
    "/auditoria/pessoas" => get registros::consultar;
    "/auditoria/sistema" => get registros::consultar;
    "/auditoria/integridade" => get registros::consultar;
    "/auditoria/csv" => post registros::baixar;
    "/usuarios" => get identidade::usuarios;
    "/avisos" => get avisos::listar;
    "/ad/grupos/{id}" => get avisos::grupo_do_ad;
    "/contas" => post permissoes::criar_conta;
    "/contas/{id}/senha" => post permissoes::refazer_senha;
    "/contas/{id}/ativa" => put permissoes::ativar_conta;
    "/equipes" => get permissoes::equipes, post permissoes::criar_equipe;
    "/equipes/{id}" => put permissoes::alterar_equipe, delete permissoes::apagar_equipe;
    "/papeis" => get permissoes::papeis, post permissoes::criar_papel;
    "/papeis/{id}" => put permissoes::alterar_papel;
    "/categorias/{id}/acessos" => get permissoes::acessos_do_grupo, put permissoes::mudar_acessos_do_grupo;
    "/canais/{id}/acessos" => get permissoes::acessos_do_canal, put permissoes::mudar_acessos_do_canal;
    "/segredos/{id}/reveladores" => get permissoes::reveladores, put permissoes::mudar_reveladores;
    "/memoria/mapa" => get memoria::mapa;
    "/memoria/lembrar" => post memoria::lembrar;
    "/memoria/abrir" => get memoria::abrir;
    "/memoria/guardar" => post memoria::guardar;
    "/canais" => get canais::listar, post canais::criar_canal;
    "/canais/{id}" => put canais::alterar_canal;
    "/canais/{id}/informacoes" => get canais::informacoes;
    "/categorias" => post canais::criar_categoria;
    "/categorias/{id}" => put canais::alterar_categoria, delete canais::apagar_categoria;
    "/importacoes" => post importacoes::enviar;
    "/importacoes/{id}" => get importacoes::obter, delete importacoes::cancelar;
    "/importacoes/{id}/aplicar" => post importacoes::aplicar;
    "/anexos" => post anexos::enviar;
    "/anexos/{id}" => get anexos::obter, delete anexos::apagar;
    "/documentos" => get documentos::listar, post documentos::criar;
    "/documentos/{id}" => get documentos::atual;
    "/documentos/{id}/revisoes" => get documentos::historico, post documentos::editar;
    "/documentos/{id}/revisoes/{numero}" => get documentos::revisao;
    "/documentos/{id}/diff" => get documentos::diff;
    "/documentos/{id}/restaurar" => post documentos::restaurar;
    "/documentos/{id}/arquivado" => put documentos::arquivar;
    "/documentos/{id}/canal" => put documentos::mover;
    "/segredos" => get segredos::listar, post segredos::criar;
    "/segredos/{id}/valor" => put segredos::trocar;
    "/segredos/{id}/revelar" => post segredos::revelar;
}

/// Deadlock ou falha de serialização desfazem a transação inteira: o pedido roda mais uma vez.
async fn repetir_disputa(pedido: Request, proximo: Next) -> Response {
    if pedido.method() == axum::http::Method::POST
        && ["/anexos", "/importacoes"].contains(&pedido.uri().path())
    {
        return proximo.run(pedido).await;
    }
    let (partes, corpo) = pedido.into_parts();
    // O mesmo limite que o `Json` do axum aplica.
    let Ok(corpo) = to_bytes(corpo, 2 * 1024 * 1024).await else {
        return Erro::PedidoInvalido.into_response();
    };
    let de_novo = Request::from_parts(partes.clone(), Body::from(corpo.clone()));
    let resposta = proximo
        .clone()
        .run(Request::from_parts(partes, Body::from(corpo)))
        .await;
    if resposta.extensions().get::<erro::Repetir>().is_none() {
        return resposta;
    }
    proximo.run(de_novo).await
}

fn app(estado: Arc<Estado>, estaticos: &Path) -> Router {
    let api = rotas()
        .fallback(|| async { Erro::NaoEncontrado })
        .layer(from_fn(repetir_disputa))
        .layer(axum::middleware::from_fn_with_state(
            estado.clone(),
            tokens::porta,
        ))
        .layer(map_response(|mut r: Response| async {
            r.headers_mut()
                .entry(header::CACHE_CONTROL)
                .or_insert(HeaderValue::from_static("no-store"));
            r
        }))
        .with_state(estado);
    paginas(estaticos).nest("/api", api)
}

fn paginas(estaticos: &Path) -> Router {
    let index = ServeFile::new(estaticos.join("index.html"));
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .fallback_service(ServeDir::new(estaticos).fallback(index))
}

/// Arquivo de segredo sem o fim de linha. Ausente conta como vazio.
fn segredo(nome: &str) -> String {
    let pasta = std::env::var("SEGREDOS").unwrap_or_else(|_| "/run/secrets".into());
    std::fs::read_to_string(Path::new(&pasta).join(nome))
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn variavel(nome: &str) -> String {
    std::env::var(nome).unwrap_or_default().trim().to_string()
}

fn banco(usuario: &str, arquivo: &str) -> Result<PgConnectOptions, Falha> {
    let senha = segredo(arquivo);
    if senha.is_empty() {
        return Err(format!("segredo {arquivo} vazio").into());
    }
    Ok(PgConnectOptions::new()
        .host("postgres")
        .database("lastro")
        .username(usuario)
        .password(&senha))
}

fn conta_local(texto: &str) -> Result<Option<ContaLocal>, Falha> {
    if texto.is_empty() {
        return Ok(None);
    }
    let (login, hash) = texto
        .split_once('\n')
        .ok_or("conta_local: esperado login e hash")?;
    if !sessao::hash_valido(hash.trim()) {
        return Err("conta_local: o hash não é Argon2id".into());
    }
    Ok(Some(ContaLocal {
        login: login.trim().into(),
        hash: hash.trim().into(),
    }))
}

/// Configuração incompleta impede a API de subir, em vez de afrouxar alguma checagem.
fn configurar() -> Result<Config, Falha> {
    let chave_hmac = segredo("chave_hmac").into_bytes();
    if chave_hmac.len() < 32 {
        return Err("chave_hmac ausente ou curta".into());
    }
    let grupo_acesso = variavel("LDAP_GRUPO_ACESSO");
    let url = variavel("LDAP_URL");
    let (modo, aviso) = Modo::ler(&variavel("AUTH_MODE"), !url.is_empty())?;
    if let Some(aviso) = aviso {
        eprintln!("aviso: {aviso}");
    }
    if modo.usa_ad() && url.is_empty() {
        return Err(
            "AUTH_MODE com AD exige LDAP_URL, LDAP_BASE, LDAP_CONTA_DN, \
                    LDAP_GRUPO_ACESSO e senha_ldap"
                .into(),
        );
    }
    let host = variavel("LASTRO_HOST");
    let endereco = Endereco::ler(
        &variavel("ENDERECO_BIND"),
        if host.is_empty() {
            "lastro.localhost"
        } else {
            &host
        },
        &variavel("LASTRO_TLS"),
        modo,
    )?;
    let diretorio: Option<Arc<dyn Diretorio>> = if !modo.usa_ad() {
        None
    } else {
        let (base, conta, senha) = (
            variavel("LDAP_BASE"),
            variavel("LDAP_CONTA_DN"),
            segredo("senha_ldap"),
        );
        if base.is_empty() || conta.is_empty() || senha.is_empty() || grupo_acesso.is_empty() {
            return Err(
                "LDAP_URL exige LDAP_BASE, LDAP_CONTA_DN, LDAP_GRUPO_ACESSO e senha_ldap".into(),
            );
        }
        Some(Arc::new(ActiveDirectory::novo(
            url,
            base,
            conta,
            senha,
            &segredo("ldap_ca"),
        )?))
    };
    let local = conta_local(&segredo("conta_local"))?;
    // Fora de loopback, o primeiro da rede a abrir a página não vira dono.
    let codigo = if endereco.loopback {
        None
    } else {
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes)?;
        Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
    };
    let bao = std::env::var("BAO_ADDR").unwrap_or_else(|_| "http://openbao:8200".into());
    let pasta = PathBuf::from(std::env::var("SEGREDOS").unwrap_or_else(|_| "/run/secrets".into()));
    Ok(Config {
        pool: PgPoolOptions::new()
            .acquire_timeout(Duration::from_secs(5))
            .connect_lazy_with(banco("lastro_app", "senha_app")?),
        cofre: Cofre::novo(bao, pasta.join("role_id"), pasta.join("secret_id")),
        diretorio,
        local,
        chave_hmac,
        grupo_acesso,
        grupo_admin: variavel("LDAP_GRUPO_ADMIN"),
        modo,
        endereco,
        codigo,
        modelo: modelo(),
        conversor: "http://conversor:8081".into(),
        livro_max: match variavel("LIVRO_MAX_MB").as_str() {
            "" => 100u64,
            v => v
                .parse()
                .map_err(|_| "LIVRO_MAX_MB precisa ser um número")?,
        }
        .saturating_mul(1024 * 1024),
    })
}

/// Vetores são opcionais: sem `MEMORIA_MODELO_URL`, a busca é só por texto.
fn modelo() -> Option<vetores::Modelo> {
    let url = variavel("MEMORIA_MODELO_URL");
    let nome = variavel("MEMORIA_MODELO");
    let nome = if nome.is_empty() {
        "embeddinggemma"
    } else {
        &nome
    };
    (!url.is_empty()).then(|| {
        let mut modelo = vetores::Modelo::novo(&url, nome);
        // Vazio: metade dos núcleos. Um por núcleo trava quando a máquina faz outras coisas.
        let metade = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).max(1));
        modelo.threads = variavel("MEMORIA_MODELO_THREADS")
            .parse()
            .ok()
            .filter(|&n| n > 0)
            .or_else(|| u32::try_from(metade).ok());
        modelo
    })
}

async fn servir() -> Result<(), Falha> {
    let estado = Arc::new(Estado::novo(configurar()?));
    if let Some(conta) = &estado.cfg.local {
        sessao::conferir_arquivo_local(&estado.cfg.pool, conta).await?;
    }
    if let Some(codigo) = &estado.cfg.codigo
        && identidade::primeiro_acesso_aberto(&estado)
            .await
            // Na dúvida imprime: um código sem uso não abre nada.
            .unwrap_or(true)
    {
        eprintln!("código de instalação (vale para criar a primeira conta): {codigo}");
    }
    if estado.cfg.diretorio.is_some() {
        permissoes::preparar_administradores(&estado).await?;
        let estado = estado.clone();
        tokio::spawn(async move {
            let mut relogio = tokio::time::interval(Duration::from_secs(300));
            loop {
                relogio.tick().await;
                if let Err(e) = sincronia::sincronizar(&estado).await {
                    eprintln!("sincronia com o AD falhou, ninguém foi desativado por ela: {e}");
                }
            }
        });
    }
    if let Err(e) = importacoes::retomar(&estado).await {
        eprintln!("não consegui encerrar as importações interrompidas: {e}");
    }
    tokio::spawn(vetores::manter(estado.clone()));
    let limpeza = estado.clone();
    tokio::spawn(async move {
        let mut relogio = tokio::time::interval(Duration::from_secs(60));
        loop {
            relogio.tick().await;
            if let Err(e) = anexos::limpar(&limpeza).await {
                eprintln!("limpeza de anexos falhou: {e}");
            }
            if let Err(e) = importacoes::limpar(&limpeza).await {
                eprintln!("limpeza de importações falhou: {e}");
            }
        }
    });
    let estaticos = std::env::var("ESTATICOS").unwrap_or_else(|_| "web/dist".into());
    let porta = tokio::net::TcpListener::bind("0.0.0.0:8080").await?;
    let app = app(estado, Path::new(&estaticos))
        .layer(from_fn(origem::so_do_proxy))
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    axum::serve(porta, app).await?;
    Ok(())
}

async fn migrar() -> Result<(), Falha> {
    let mut conexao = PgConnection::connect_with(&banco("lastro_dono", "senha_dono")?).await?;
    sqlx::migrate!("../../migrations").run(&mut conexao).await?;
    conexao.close().await?;
    Ok(())
}

fn gerar_conta_local(login: &str) -> Result<(), Falha> {
    let senha = if std::io::stdin().is_terminal() {
        let senha = rpassword::prompt_password("Senha da conta local: ")?;
        if rpassword::prompt_password("Repita: ")? != senha {
            return Err("as senhas não conferem".into());
        }
        senha
    } else {
        let mut linha = String::new();
        std::io::stdin().lock().read_line(&mut linha)?;
        linha.trim_end_matches(['\r', '\n']).to_string()
    };
    if senha.chars().count() < 12 {
        return Err("use pelo menos 12 caracteres".into());
    }
    println!("{login}\n{}", sessao::hash_senha(&senha)?);
    Ok(())
}

fn main() -> Result<(), Falha> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [comando, formato] = args.as_slice()
        && comando == "tratar-imagem"
    {
        return anexos::processo_decoder(formato == "pacote");
    }
    if let [comando, caminho] = args.as_slice()
        && comando == "converter-arquivo"
    {
        return conversor::processo(caminho);
    }
    executar(args)
}

#[tokio::main]
async fn executar(args: Vec<String>) -> Result<(), Falha> {
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["servir"] => servir().await?,
        ["migrar"] => migrar().await?,
        ["conversor"] => conversor::servir().await?,
        ["conta-local", login] => gerar_conta_local(login)?,
        ["executor"] => executor::executar().await?,
        ["pacote", ref resto @ ..] => pacote::executar(configurar()?, resto).await?,
        _ => {
            return Err(
                "uso: lastro servir | migrar | conversor | executor | conta-local <login> | pacote …".into(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod testes_estaticos {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn healthz_estaticos_e_fallback() {
        let dir = std::env::temp_dir().join(format!("lastro-api-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "pagina").unwrap();
        std::fs::write(dir.join("a.txt"), "arquivo").unwrap();

        for (rota, esperado) in [
            ("/healthz", "ok"),
            ("/", "pagina"),
            ("/a.txt", "arquivo"),
            ("/documentos/1", "pagina"),
            ("/../../etc/passwd", "pagina"),
        ] {
            let pedido = Request::get(rota).body(Body::empty()).unwrap();
            let resposta = paginas(&dir).oneshot(pedido).await.unwrap();
            assert_eq!(resposta.status(), 200, "{rota}");
            let corpo = axum::body::to_bytes(resposta.into_body(), 1024)
                .await
                .unwrap();
            assert_eq!(corpo, esperado, "{rota}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
