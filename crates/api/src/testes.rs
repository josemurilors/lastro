//! Testes de integração. Os `ignore` precisam de `testes/api.sh`.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Request, StatusCode, header},
};
use lastro_vault::Cofre;
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgPool, postgres::PgConnectOptions};
use tower::ServiceExt;

use crate::{
    estado::{Config, ContaLocal, Estado},
    identidade::{Endereco, Modo},
    ldap::{Conferidas, Diretorio, ErroAd, Futuro, GrupoAd, Pessoa},
};

const SENHA_LOCAL: &str = "senha da conta local";

#[derive(Default)]
struct AdFalso {
    contas: Mutex<Vec<(Pessoa, String)>>,
    fora: AtomicBool,
    binds: AtomicUsize,
}

impl AdFalso {
    fn conta(&self, login: &str, grupos: &[&str]) {
        let mut contas = self.contas.lock().unwrap();
        let pessoa = Pessoa {
            guid: format!("00000000-0000-0000-0000-{:012}", contas.len() + 1),
            login: login.into(),
            nome: format!("Pessoa {login}"),
            ativo: true,
            grupos: grupos.iter().map(|g| g.to_string()).collect(),
            grupos_guid: grupos.iter().map(|g| guid_de_grupo(g)).collect(),
        };
        contas.push((pessoa, format!("senha-{login}")));
    }

    fn mudar(&self, login: &str, f: impl FnOnce(&mut Pessoa)) {
        let mut contas = self.contas.lock().unwrap();
        let p = &mut contas.iter_mut().find(|c| c.0.login == login).unwrap().0;
        f(p);
        p.grupos_guid = p.grupos.iter().map(|g| guid_de_grupo(g)).collect();
    }

    fn apagar(&self, login: &str) {
        self.contas.lock().unwrap().retain(|c| c.0.login != login);
    }

    fn no_ar(&self) -> Result<(), ErroAd> {
        if self.fora.load(Ordering::SeqCst) {
            Err(ErroAd::Indisponivel("fora".into()))
        } else {
            Ok(())
        }
    }
}

impl Diretorio for AdFalso {
    fn autenticar<'a>(
        &'a self,
        login: &'a str,
        senha: &'a str,
    ) -> Futuro<'a, Result<Pessoa, ErroAd>> {
        Box::pin(async move {
            self.no_ar()?;
            self.binds.fetch_add(1, Ordering::SeqCst);
            let contas = self.contas.lock().unwrap();
            let conta = contas
                .iter()
                .find(|c| c.0.login == login && c.1 == senha && c.0.ativo);
            conta.map(|c| c.0.clone()).ok_or(ErroAd::Credenciais)
        })
    }

    fn grupo<'a>(&'a self, nome: &'a str) -> Futuro<'a, Result<Option<GrupoAd>, ErroAd>> {
        Box::pin(async move {
            self.no_ar()?;
            Ok(Some(GrupoAd {
                guid: guid_de_grupo(nome),
                local: format!("CN={nome},OU=Grupos,DC=exemplo"),
            }))
        })
    }

    fn conferir<'a>(&'a self, guids: &'a [String]) -> Futuro<'a, Result<Conferidas, ErroAd>> {
        Box::pin(async move {
            self.no_ar()?;
            let contas = self.contas.lock().unwrap();
            Ok(guids
                .iter()
                .map(|g| Ok(contas.iter().find(|c| &c.0.guid == g).map(|c| c.0.clone())))
                .collect())
        })
    }
}

/// O `objectGUID` do AD falso: fixo por nome, sem diferenciar caixa.
fn guid_de_grupo(nome: &str) -> String {
    let h = lastro_core::pacote::resumo(&nome.to_lowercase(), "grupo", "");
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

struct Ambiente {
    app: Router,
    estado: Arc<Estado>,
    ad: Arc<AdFalso>,
    /// Superusuário no banco do teste, para sabotar.
    raiz: PgPool,
}

fn opcoes(usuario: &str, senha: &str, banco: &str) -> PgConnectOptions {
    let endereco = std::env::var("TESTE_PG").expect("rode por testes/api.sh");
    let (host, porta) = endereco.rsplit_once(':').unwrap();
    PgConnectOptions::new()
        .host(host)
        .port(porta.parse().unwrap())
        .username(usuario)
        .password(senha)
        .database(banco)
}

async fn ambiente_com(cofre_url: Option<&str>) -> Ambiente {
    ambiente_sob(cofre_url, |_| {}).await
}

/// `ajustar` muda a configuração antes de a API subir.
async fn ambiente_sob(cofre_url: Option<&str>, ajustar: impl FnOnce(&mut Config)) -> Ambiente {
    static N: AtomicUsize = AtomicUsize::new(0);
    let banco = format!(
        "t_{}_{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    );
    let admin = PgPool::connect_with(opcoes("postgres", "teste-postgres", "postgres"))
        .await
        .unwrap();
    sqlx::query(AssertSqlSafe(format!(
        "CREATE DATABASE {banco} TEMPLATE lastro OWNER lastro_dono"
    )))
    .execute(&admin)
    .await
    .unwrap();
    admin.close().await;

    let pool = PgPool::connect_with(opcoes("lastro_app", "teste-app", &banco))
        .await
        .unwrap();
    let raiz = PgPool::connect_with(opcoes("postgres", "teste-postgres", &banco))
        .await
        .unwrap();
    let dir = PathBuf::from(std::env::var("TESTE_BAO_DIR").unwrap());
    let url = cofre_url
        .map(str::to_string)
        .unwrap_or_else(|| std::env::var("TESTE_BAO").unwrap());
    let cofre = Cofre::novo(url, dir.join("role_id"), dir.join("secret_id"));

    let ad = Arc::new(AdFalso::default());
    ad.conta("ana", &["equipe", "rede"]);
    ad.conta("beto", &["equipe"]);
    ad.conta("chefe", &["equipe", "equipe-admin"]);
    ad.conta("fora", &["outros"]);

    let mut cfg = Config {
        pool,
        cofre,
        diretorio: Some(ad.clone()),
        local: Some(ContaLocal {
            login: "local".into(),
            hash: crate::sessao::hash_senha(SENHA_LOCAL).unwrap(),
        }),
        chave_hmac: b"chave-de-teste-com-32-caracteres".to_vec(),
        grupo_acesso: "equipe".into(),
        grupo_admin: "equipe-admin".into(),
        modo: Modo::Both,
        endereco: Endereco::ler("127.0.0.1", "lastro.localhost", "", Modo::Both).unwrap(),
        codigo: None,
        modelo: None,
        // Porta sem ninguém: os testes de importação sobem um conversor simulado.
        conversor: "http://127.0.0.1:1".into(),
        livro_max: 1024 * 1024,
    };
    ajustar(&mut cfg);
    // Sem AD e sem `conta_local`: instalação nova, sem o que os outros testes preparam.
    let nova = cfg.diretorio.is_none() && cfg.local.is_none();
    let estado = Arc::new(Estado::novo(cfg));
    if !nova {
        // Como na instalação: o vínculo do grupo de administradores nasce pendente e é confirmado.
        crate::permissoes::preparar_administradores(&estado)
            .await
            .unwrap();
        sqlx::query("UPDATE equipe_ad SET guid = $1::uuid WHERE nome = 'equipe-admin'")
            .bind(guid_de_grupo("equipe-admin"))
            .execute(&raiz)
            .await
            .unwrap();
        // As equipes que a conversão criaria dos grupos em uso, já confirmadas.
        for nome in ["equipe", "rede", "outros"] {
            sqlx::query(
                "WITH e AS (INSERT INTO equipes (nome) VALUES ($1) RETURNING id)
             INSERT INTO equipe_ad (equipe_id, nome, guid) SELECT id, $1, $2::uuid FROM e",
            )
            .bind(nome)
            .bind(guid_de_grupo(nome))
            .execute(&raiz)
            .await
            .unwrap();
        }
    }
    let app = crate::app(estado.clone(), &dir);
    Ambiente {
        app,
        estado,
        ad,
        raiz,
    }
}

async fn ambiente() -> Ambiente {
    ambiente_com(None).await
}

#[derive(Clone)]
struct Cliente {
    app: Router,
    cookie: Option<String>,
    csrf: Option<String>,
}

impl Cliente {
    async fn pedir(
        &self,
        metodo: &str,
        rota: &str,
        corpo: Option<Value>,
    ) -> (StatusCode, Value, HeaderMap) {
        let mut p = Request::builder().method(metodo).uri(format!("/api{rota}"));
        if let Some(c) = &self.cookie {
            p = p.header(header::COOKIE, c);
        }
        if let Some(c) = &self.csrf {
            p = p.header("x-csrf", c);
        }
        let corpo = match corpo {
            Some(v) => {
                p = p.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        let r = self
            .app
            .clone()
            .oneshot(p.body(corpo).unwrap())
            .await
            .unwrap();
        let (partes, corpo) = r.into_parts();
        let bytes = axum::body::to_bytes(corpo, 1 << 22).await.unwrap();
        let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (partes.status, v, partes.headers)
    }

    async fn get(&self, rota: &str) -> Value {
        let (status, v, _) = self.pedir("GET", rota, None).await;
        assert_eq!(status, 200, "GET {rota}: {v}");
        v
    }

    async fn status(&self, metodo: &str, rota: &str, corpo: Value) -> StatusCode {
        self.pedir(metodo, rota, Some(corpo)).await.0
    }

    async fn entrar(
        a: &Ambiente,
        rota: &str,
        login: &str,
        senha: &str,
    ) -> Result<Cliente, StatusCode> {
        let mut c = Cliente {
            app: a.app.clone(),
            cookie: None,
            csrf: None,
        };
        let (status, v, h) = c
            .pedir(
                "POST",
                rota,
                Some(json!({ "login": login, "senha": senha })),
            )
            .await;
        if status != 200 {
            return Err(status);
        }
        let cookie = h[header::SET_COOKIE].to_str().unwrap();
        c.cookie = Some(cookie.split(';').next().unwrap().to_string());
        c.csrf = Some(v["csrf"].as_str().unwrap().to_string());
        Ok(c)
    }

    async fn ad(a: &Ambiente, login: &str) -> Cliente {
        Self::entrar(a, "/sessao", login, &format!("senha-{login}"))
            .await
            .unwrap()
    }

    async fn local(a: &Ambiente) -> Cliente {
        Self::entrar(a, "/sessao/local", "local", SENHA_LOCAL)
            .await
            .unwrap()
    }

    /// Cria um documento e devolve o id.
    async fn doc(&self, titulo: &str, conteudo: &str) -> i64 {
        let corpo = json!({ "tipo": "doc", "canal_id": 1, "titulo": titulo, "conteudo": conteudo });
        let (status, v, _) = self.pedir("POST", "/documentos", Some(corpo)).await;
        assert_eq!(status, 201, "{v}");
        v["id"].as_i64().unwrap()
    }

    async fn segredo(&self, grupo: &str, valor: &str) -> String {
        let corpo =
            json!({ "rotulo": "switch", "tipo": "senha", "grupo_leitura": grupo, "valor": valor });
        let (status, v, _) = self.pedir("POST", "/segredos", Some(corpo)).await;
        assert_eq!(status, 201, "{v}");
        v["id"].as_str().unwrap().to_string()
    }

    async fn confirmar(&self, senha: &str) -> StatusCode {
        self.status("POST", "/sessao/confirmar", json!({ "senha": senha }))
            .await
    }

    async fn revelar(&self, id: &str) -> (StatusCode, Value, HeaderMap) {
        self.pedir("POST", &format!("/segredos/{id}/revelar"), None)
            .await
    }
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn sessao_entrar_quem_sou_e_sair() {
    let a = ambiente().await;
    let anonimo = Cliente {
        app: a.app.clone(),
        cookie: None,
        csrf: None,
    };
    assert_eq!(anonimo.pedir("GET", "/sessao", None).await.0, 401);
    assert_eq!(anonimo.pedir("GET", "/documentos", None).await.0, 401);

    let (status, _, h) = anonimo
        .pedir(
            "POST",
            "/sessao",
            Some(json!({"login":"ana","senha":"senha-ana"})),
        )
        .await;
    assert_eq!(status, 200);
    let cookie = h[header::SET_COOKIE].to_str().unwrap();
    for parte in [
        "__Host-sessao=",
        "Path=/",
        "HttpOnly",
        "Secure",
        "SameSite=Strict",
    ] {
        assert!(cookie.contains(parte), "{cookie}");
    }
    assert!(!cookie.contains("Domain"));

    let ana = Cliente::ad(&a, "ana").await;
    let eu = ana.get("/sessao").await;
    assert_eq!(
        (
            eu["login"].as_str(),
            eu["tipo"].as_str(),
            eu["admin"].as_bool()
        ),
        (Some("ana"), Some("pessoa"), Some(false))
    );
    assert_eq!(eu["csrf"].as_str(), ana.csrf.as_deref());
    assert_eq!(ana.pedir("DELETE", "/sessao", None).await.0, 204);
    assert_eq!(ana.pedir("GET", "/sessao", None).await.0, 401);

    assert_eq!(
        Cliente::entrar(&a, "/sessao", "fora", "senha-fora")
            .await
            .err(),
        Some(StatusCode::UNAUTHORIZED)
    );
    let binds = a.ad.binds.load(Ordering::SeqCst);
    assert_eq!(
        Cliente::entrar(&a, "/sessao", "ana", "").await.err(),
        Some(StatusCode::UNAUTHORIZED)
    );
    assert_eq!(
        a.ad.binds.load(Ordering::SeqCst),
        binds,
        "senha vazia não chega ao AD"
    );

    // Texto digitado por quem não é conhecido não vai para a auditoria.
    assert_eq!(
        Cliente::entrar(&a, "/sessao", "MinhaSenhaNoLogin", "x")
            .await
            .err(),
        Some(StatusCode::UNAUTHORIZED)
    );
    let rastro: i64 =
        sqlx::query_scalar("SELECT count(*) FROM auditoria a WHERE a::text ILIKE '%minhasenha%'")
            .fetch_one(&a.raiz)
            .await
            .unwrap();
    assert_eq!(rastro, 0);

    a.ad.fora.store(true, Ordering::SeqCst);
    assert_eq!(
        Cliente::entrar(&a, "/sessao", "ana", "senha-ana")
            .await
            .err(),
        Some(StatusCode::SERVICE_UNAVAILABLE)
    );
    let local = Cliente::local(&a).await;
    assert_eq!(local.confirmar(SENHA_LOCAL).await, 204);
    assert_eq!(local.get("/sessao").await["tipo"], "local");
    let alertas: i64 = sqlx::query_scalar("SELECT count(*) FROM auditoria WHERE acao = 'sessao.local' AND detalhes->>'alerta' = 'true'")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    assert_eq!(alertas, 1);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn tentativas_demais_dao_429_ate_com_a_senha_certa() {
    let a = ambiente().await;
    for _ in 0..5 {
        assert_eq!(
            Cliente::entrar(&a, "/sessao/local", "local", "errada")
                .await
                .err(),
            Some(StatusCode::UNAUTHORIZED)
        );
    }
    assert_eq!(
        Cliente::entrar(&a, "/sessao/local", "local", SENHA_LOCAL)
            .await
            .err(),
        Some(StatusCode::TOO_MANY_REQUESTS)
    );
    // Outro login, do mesmo endereço, não fica preso.
    Cliente::ad(&a, "ana").await;
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn escrita_sem_csrf_e_recusada() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    let doc = json!({ "tipo": "doc", "canal_id": 1, "titulo": "t", "conteudo": "c" });
    for csrf in [None, Some("errado".to_string())] {
        let sem = Cliente {
            csrf,
            ..ana.clone()
        };
        assert_eq!(sem.status("POST", "/documentos", doc.clone()).await, 403);
        assert_eq!(sem.pedir("DELETE", "/sessao", None).await.0, 403);
        assert_eq!(sem.confirmar("senha-ana").await, 403);
    }
    assert_eq!(
        ana.get("/documentos").await["itens"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn catalogo_inclui_paginas_fora_dos_200_resultados() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    for i in 0..201 {
        ana.doc(&format!("Pagina {i}"), "texto").await;
    }
    for (rota, total) in [("/documentos", 200), ("/documentos?catalogo=true", 201)] {
        assert_eq!(
            ana.get(rota).await["itens"].as_array().unwrap().len(),
            total
        );
    }
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn documentos_editar_conflito_diff_restaurar_arquivar() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    let beto = Cliente::ad(&a, "beto").await;
    let id = ana
        .doc("Impressão", "porta 80\n<script>alert(1)</script>\n[[Rede]]")
        .await;

    let d = ana.get(&format!("/documentos/{id}")).await;
    assert_eq!(d["numero"], 1);
    assert_eq!(
        d["conteudo"], "porta 80\n<script>alert(1)</script>\n[[Rede]]",
        "HTML volta como texto"
    );
    assert!(d.get("estado_revisao").is_none());
    assert_eq!(d["links"], json!([{ "texto": "Rede", "destino_id": null }]));

    // O alvo passa a existir: o link pendente aponta para ele.
    let rede = beto.doc("rede", "x").await;
    assert_eq!(
        ana.get(&format!("/documentos/{id}")).await["links"][0]["destino_id"],
        rede
    );

    // Autor vem da sessão, mesmo que o corpo diga outra coisa.
    let edicao = json!({ "base_numero": 1, "titulo": "Impressão", "conteudo": "porta 443\n", "autor_id": 1, "autor": "ana" });
    assert_eq!(
        beto.status("POST", &format!("/documentos/{id}/revisoes"), edicao)
            .await,
        201
    );
    assert_eq!(
        ana.get(&format!("/documentos/{id}")).await["autor"]["login"],
        "beto"
    );

    let velha = json!({ "base_numero": 1, "titulo": "Impressão", "conteudo": "minha versão" });
    let (status, v, _) = ana
        .pedir("POST", &format!("/documentos/{id}/revisoes"), Some(velha))
        .await;
    assert_eq!(status, 409);
    assert_eq!(
        (
            v["atual"]["numero"].as_i64(),
            v["atual"]["conteudo"].as_str()
        ),
        (Some(2), Some("porta 443\n"))
    );

    let diff = ana.get(&format!("/documentos/{id}/diff?de=1&ate=2")).await;
    assert!(
        diff["blocos"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["mudou"] == true)
    );

    let restaurar = |base: i64| json!({ "numero": 1, "base_numero": base });
    let rota = format!("/documentos/{id}/restaurar");
    assert_eq!(ana.status("POST", &rota, restaurar(1)).await, 409);
    assert_eq!(ana.status("POST", &rota, restaurar(2)).await, 201);
    let d = ana.get(&format!("/documentos/{id}")).await;
    assert_eq!(d["numero"], 3);
    assert!(d["conteudo"].as_str().unwrap().contains("porta 80"));
    let hist = ana.get(&format!("/documentos/{id}/revisoes")).await;
    assert_eq!(hist["itens"].as_array().unwrap().len(), 3);
    assert_eq!(hist["itens"][0]["restaurada_de"], 1);
    assert_eq!(hist["itens"][1]["linhas_menos"], 3);
    assert_eq!(
        ana.get(&format!("/documentos/{id}/revisoes/2")).await["conteudo"],
        "porta 443\n"
    );

    // Busca sem acento e filtro de tipo.
    assert_eq!(
        ana.get("/documentos?q=impressao").await["itens"][0]["id"],
        id
    );
    assert_eq!(
        ana.get("/documentos?tipo=runbook").await["itens"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    let rota = format!("/documentos/{id}/arquivado");
    assert_eq!(
        ana.status("PUT", &rota, json!({ "arquivado": true })).await,
        204
    );
    assert!(ana.get(&format!("/documentos/{id}")).await["arquivado_em"].is_string());
    assert_eq!(
        ana.status("PUT", &rota, json!({ "arquivado": false }))
            .await,
        204
    );
    assert_eq!(
        ana.status(
            "PUT",
            "/documentos/999/arquivado",
            json!({ "arquivado": true })
        )
        .await,
        404
    );
    for rota in [
        "/documentos/999",
        "/documentos/999/revisoes",
        "/documentos/1/revisoes/99",
        "/documentos/1/diff?de=1&ate=99",
        "/nao-existe",
    ] {
        assert_eq!(ana.pedir("GET", rota, None).await.0, 404, "{rota}");
    }

    let local = Cliente::local(&a).await;
    assert_eq!(local.confirmar(SENHA_LOCAL).await, 204);
    let (_, canal_ia) = espaco_ia(&local, "robo").await;
    let h = json!({ "tipo": "doc", "canal_id": canal_ia, "titulo": "h", "conteudo": "c" });
    let (_, v, _) = local.pedir("POST", "/documentos", Some(h)).await;
    assert_eq!(
        local.get(&format!("/documentos/{}", v["id"])).await["estado_revisao"],
        "nao_revisado"
    );
    assert_eq!(
        ana.status(
            "POST",
            "/documentos",
            json!({ "tipo": "outro", "canal_id": 1, "titulo": "t", "conteudo": "c" })
        )
        .await,
        422
    );
    assert_eq!(
        ana.status(
            "POST",
            "/documentos",
            json!({ "tipo": "doc", "canal_id": 1, "titulo": "  ", "conteudo": "c" })
        )
        .await,
        422
    );

    let feed = ana.get("/feed?limite=2").await;
    assert_eq!(feed["itens"].as_array().unwrap().len(), 2);
    let resto = ana
        .get(&format!("/feed?limite=50&antes={}", feed["proximo"]))
        .await;
    assert!(resto["itens"][0]["seq"].as_i64() < feed["itens"][1]["seq"].as_i64());
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn senha_cadastrada_e_barrada_em_texto_titulo_e_resumo() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    let id = ana.doc("limpo", "antes era Ab:12=xy aqui").await; // ainda não cadastrada
    let limpa = json!({ "base_numero": 1, "titulo": "limpo", "conteudo": "sem nada" });
    assert_eq!(
        ana.status("POST", &format!("/documentos/{id}/revisoes"), limpa)
            .await,
        201
    );
    ana.segredo("rede", "Ab:12=xy").await;

    for texto in [
        "Ab:12=xy",
        "use \"ab:12=XY\" no switch",
        "https://u:Ab:12=xy@host.exemplo",
        "?p=Ab%3A12%3Dxy",
    ] {
        for campo in ["titulo", "conteudo", "resumo"] {
            a.estado.recusas.lock().unwrap().clear(); // o limite tem teste próprio
            let mut novo = json!({ "tipo": "doc", "canal_id": 1, "titulo": "t", "conteudo": "c", "resumo": "r" });
            novo[campo] = texto.into();
            let (status, v, _) = ana.pedir("POST", "/documentos", Some(novo.clone())).await;
            assert_eq!(status, 422, "{campo}: {texto}");
            assert!(
                !v.to_string().to_lowercase().contains("ab:12"),
                "a resposta não repete a senha"
            );
            novo["base_numero"] = 2.into();
            assert_eq!(
                ana.status("POST", &format!("/documentos/{id}/revisoes"), novo)
                    .await,
                422
            );
        }
    }
    a.estado.recusas.lock().unwrap().clear();
    let restaurar = json!({ "numero": 1, "base_numero": 2 });
    assert_eq!(
        ana.status("POST", &format!("/documentos/{id}/restaurar"), restaurar)
            .await,
        422
    );
    let rotulo = json!({ "rotulo": "senha Ab:12=xy", "tipo": "senha", "grupo_leitura": "rede", "valor": "outra-coisa-longa" });
    assert_eq!(ana.status("POST", "/segredos", rotulo).await, 422);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn segredos_grupo_confirmacao_e_troca() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    let beto = Cliente::ad(&a, "beto").await;
    let chefe = Cliente::ad(&a, "chefe").await;
    assert_eq!(chefe.confirmar("senha-chefe").await, 204);

    let corpo = json!({ "rotulo": "sw", "tipo": "senha", "grupo_leitura": "rede", "valor": "Valor-Secreto-1" });
    assert_eq!(beto.status("POST", "/segredos", corpo.clone()).await, 403);
    let (status, v, _) = ana.pedir("POST", "/segredos", Some(corpo)).await;
    assert_eq!(status, 201);
    let id = v["id"].as_str().unwrap().to_string();
    assert_eq!(
        (v["placeholder"].as_str(), v["protegida"].as_bool()),
        (Some(format!("{{{{secret:{id}}}}}").as_str()), Some(true))
    );
    assert_eq!(
        ana.status(
            "POST",
            "/segredos",
            json!({ "rotulo": "c", "tipo": "pin", "grupo_leitura": "rede", "valor": "1234" })
        )
        .await,
        201
    );

    let lista = beto.get("/segredos").await;
    assert!(!lista.to_string().contains("Valor-Secreto"));
    assert_eq!(
        lista["itens"].as_array().unwrap().len(),
        0,
        "rótulo só para o grupo"
    );
    assert_eq!(
        ana.get("/segredos").await["itens"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // Fora do grupo, nem confirmando a senha; administrador também não.
    assert_eq!(beto.confirmar("senha-beto").await, 204);
    assert_eq!(beto.revelar(&id).await.0, 404);
    assert_eq!(chefe.confirmar("senha-chefe").await, 204);
    assert_eq!(chefe.revelar(&id).await.0, 404);
    assert_eq!(
        beto.status(
            "PUT",
            &format!("/segredos/{id}/valor"),
            json!({ "valor": "Outro-Valor-2" })
        )
        .await,
        404
    );
    assert_eq!(beto.revelar("00000000").await.0, 404);

    assert_eq!(ana.revelar(&id).await.0, 428);
    assert_eq!(ana.confirmar("errada").await, 401);
    assert_eq!(ana.revelar(&id).await.0, 428);
    assert_eq!(ana.confirmar("senha-ana").await, 204);
    let (status, v, h) = ana.revelar(&id).await;
    assert_eq!(
        (status.as_u16(), v["valor"].as_str()),
        (200, Some("Valor-Secreto-1"))
    );
    assert_eq!(h[header::CACHE_CONTROL], "no-store");

    assert_eq!(
        ana.status(
            "PUT",
            &format!("/segredos/{id}/valor"),
            json!({ "valor": "Outro-Valor-2" })
        )
        .await,
        200
    );
    assert_eq!(ana.revelar(&id).await.1["valor"], "Outro-Valor-2");
    // A senha antiga continua barrada.
    for v in ["Valor-Secreto-1", "Outro-Valor-2"] {
        assert_eq!(
            ana.status(
                "POST",
                "/documentos",
                json!({ "tipo": "doc", "canal_id": 1, "titulo": "t", "conteudo": v })
            )
            .await,
            422
        );
    }

    // A conta local revela com o AD fora do ar.
    a.ad.fora.store(true, Ordering::SeqCst);
    let local = Cliente::local(&a).await;
    assert_eq!(local.confirmar(SENHA_LOCAL).await, 204);
    assert_eq!(local.confirmar(SENHA_LOCAL).await, 204);
    assert_eq!(local.revelar(&id).await.0, 200);

    let feed = ana.get("/feed").await;
    assert!(
        feed["itens"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["acao"] == "segredo.trocado" && i["rotulo"] == "sw")
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn sem_auditoria_o_segredo_nao_sai_e_o_erro_nao_vaza() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    let id = ana.segredo("rede", "Valor-Secreto-1").await;
    assert_eq!(ana.confirmar("senha-ana").await, 204);
    sqlx::query("REVOKE EXECUTE ON FUNCTION auditar(bigint, text, text, jsonb) FROM lastro_app")
        .execute(&a.raiz)
        .await
        .unwrap();
    let (status, v, _) = ana.revelar(&id).await;
    assert_eq!(status, 500);
    assert_eq!(v, json!({ "erro": "erro interno" }));
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn cofre_fora_da_503_e_o_resto_funciona() {
    let a = ambiente_com(Some("http://127.0.0.1:1")).await;
    let ana = Cliente::ad(&a, "ana").await;
    assert_eq!(ana.pedir("GET", "/segredos", None).await.0, 503);
    let corpo = json!({ "rotulo": "sw", "tipo": "senha", "grupo_leitura": "rede", "valor": "Valor-Secreto-1" });
    assert_eq!(ana.status("POST", "/segredos", corpo).await, 503);
    assert_eq!(ana.confirmar("senha-ana").await, 204);
    // Linha criada como se o cofre tivesse caído depois do cadastro.
    sqlx::query("INSERT INTO segredos (id, rotulo, tipo, caminho_cofre, grupo_leitura, criado_por, alterado_por, responsavel_id)
                 SELECT 'aaaaaaaa', 'r', 't', 'aaaaaaaa', 'rede', id, id, id FROM usuarios WHERE login = 'ana'")
        .execute(&a.raiz)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO reveladores (segredo_id, usuario_id) SELECT id, responsavel_id FROM segredos",
    )
    .execute(&a.raiz)
    .await
    .unwrap();
    assert_eq!(ana.revelar("aaaaaaaa").await.0, 503);
    assert_eq!(
        ana.status(
            "PUT",
            "/segredos/aaaaaaaa/valor",
            json!({ "valor": "Outro-Valor-2" })
        )
        .await,
        503
    );
    let id = ana.doc("t", "c").await;
    ana.get(&format!("/documentos/{id}")).await;
    ana.get("/feed").await;
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn autor_desativado_pelo_ad() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    let beto = Cliente::ad(&a, "beto").await;
    let chefe = Cliente::ad(&a, "chefe").await;
    assert_eq!(chefe.confirmar("senha-chefe").await, 204);
    let id = ana.doc("t", "c").await;
    let segredo = ana.segredo("rede", "Valor-Secreto-1").await;
    ana.confirmar("senha-ana").await;
    assert_eq!(ana.revelar(&segredo).await.0, 200);
    assert_eq!(
        beto.status(
            "POST",
            &format!("/documentos/{id}/revisoes"),
            json!({ "base_numero": 1, "titulo": "t", "conteudo": "d" })
        )
        .await,
        201
    );

    // AD fora do ar não desativa ninguém.
    a.ad.mudar("ana", |p| p.ativo = false);
    a.ad.fora.store(true, Ordering::SeqCst);
    assert!(crate::sincronia::sincronizar(&a.estado).await.is_err());
    assert_eq!(ana.pedir("GET", "/sessao", None).await.0, 200);
    a.ad.fora.store(false, Ordering::SeqCst);

    crate::sincronia::sincronizar(&a.estado).await.unwrap();
    assert_eq!(ana.pedir("GET", "/sessao", None).await.0, 401);
    let velha = chefe.get(&format!("/documentos/{id}/revisoes/1")).await;
    assert_eq!(
        velha["autor"],
        json!({ "nome": "Pessoa ana", "login": "ana", "ativo": false, "ia": false })
    );
    let feed = chefe.get("/feed").await;
    let da_ana = feed["itens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["autor"]["login"] == "ana")
        .unwrap();
    assert_eq!(da_ana["autor"]["ativo"], false);

    // O administrador fora do grupo do segredo não vê o rótulo; a conta local vê.
    let sem_grupo = chefe.get("/usuarios").await;
    assert!(!sem_grupo.to_string().contains("switch"));
    let usuarios = Cliente::local(&a).await.get("/usuarios").await;
    let u = usuarios["itens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["login"] == "ana")
        .unwrap();
    assert_eq!(
        u["segredos_revelados"],
        json!([{ "id": segredo, "rotulo": "switch" }])
    );
    let visto_por_beto = beto.get("/usuarios").await;
    assert!(!visto_por_beto.to_string().contains("segredos_revelados"));

    // Reativada no AD, o rótulo some.
    a.ad.mudar("ana", |p| p.ativo = true);
    crate::sincronia::sincronizar(&a.estado).await.unwrap();
    assert_eq!(
        chefe.get(&format!("/documentos/{id}/revisoes/1")).await["autor"]["ativo"],
        true
    );

    // Sair do grupo derruba a sessão sem desativar; conta apagada desativa.
    a.ad.mudar("beto", |p| p.grupos.clear());
    a.ad.apagar("ana");
    crate::sincronia::sincronizar(&a.estado).await.unwrap();
    assert_eq!(beto.pedir("GET", "/sessao", None).await.0, 401);
    let usuarios = chefe.get("/usuarios").await;
    let ativo = |login: &str| {
        usuarios["itens"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["login"] == login)
            .unwrap()["ativo"]
            .clone()
    };
    assert_eq!((ativo("beto"), ativo("ana")), (json!(true), json!(false)));

    // Ninguém encontrado é sinal de base errada, não de demissão geral.
    a.ad.apagar("beto");
    a.ad.apagar("chefe");
    assert!(crate::sincronia::sincronizar(&a.estado).await.is_err());
    assert_eq!(chefe.pedir("GET", "/sessao", None).await.0, 200);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn auditoria_so_para_administradores() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    assert_eq!(ana.pedir("GET", "/auditoria", None).await.0, 403);
    let chefe = Cliente::ad(&a, "chefe").await;
    assert_eq!(chefe.confirmar("senha-chefe").await, 204);
    let v = chefe.get("/auditoria?acao=sessao.entrou").await;
    assert_eq!(v["itens"].as_array().unwrap().len(), 2);
    let v = chefe
        .get(&format!(
            "/auditoria?acao=sessao.entrou&antes={}",
            v["itens"][0]["seq"]
        ))
        .await;
    assert_eq!(v["itens"].as_array().unwrap().len(), 1);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn filtro_nao_vira_oraculo() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    let beto = Cliente::ad(&a, "beto").await;
    let id = ana.doc("antigo", "senha Ab:12=xy").await;
    let limpa = json!({ "base_numero": 1, "titulo": "antigo", "conteudo": "nada" });
    assert_eq!(
        ana.status("POST", &format!("/documentos/{id}/revisoes"), limpa)
            .await,
        201
    );
    ana.segredo("rede", "Ab:12=xy").await;
    // Cadastrar o que já está escrito conta como palpite; aqui interessa o filtro.
    a.estado.recusas.lock().unwrap().clear();

    let criar =
        |texto: &str| json!({ "tipo": "doc", "canal_id": 1, "titulo": "t", "conteudo": texto });
    let editar = |texto: &str| json!({ "base_numero": 2, "titulo": "t", "conteudo": texto });
    let restaurar = json!({ "numero": 1, "base_numero": 2 });
    let segredo = |rotulo: &str| json!({ "rotulo": rotulo, "tipo": "senha", "grupo_leitura": "rede", "valor": "outro-valor-longo" });
    let revisoes = format!("/documentos/{id}/revisoes");
    let restauracao = format!("/documentos/{id}/restaurar");

    // Uma recusa por cada caminho de escrita, mais uma.
    for (metodo, rota, corpo) in [
        ("POST", "/documentos", criar("Ab:12=xy")),
        ("POST", &revisoes, editar("Ab:12=xy")),
        ("POST", &restauracao, restaurar.clone()),
        ("POST", "/segredos", segredo("Ab:12=xy")),
        ("POST", "/documentos", criar("ab:12=XY")),
    ] {
        assert_eq!(ana.status(metodo, rota, corpo).await, 422, "{rota}");
    }
    for (rota, corpo) in [
        ("/documentos", criar("texto limpo")),
        (revisoes.as_str(), editar("texto limpo")),
        (restauracao.as_str(), restaurar.clone()),
        ("/segredos", segredo("limpo")),
    ] {
        assert_eq!(ana.status("POST", rota, corpo).await, 429, "{rota}");
    }
    // Ler continua, e o limite é por pessoa.
    ana.get("/documentos").await;
    assert_eq!(
        beto.status("POST", "/documentos", criar("texto limpo"))
            .await,
        201
    );

    let registros: Vec<(i64, Value)> = sqlx::query_as(
        "SELECT ator_id, detalhes FROM auditoria WHERE acao = 'texto.barrado' ORDER BY seq",
    )
    .fetch_all(&a.raiz)
    .await
    .unwrap();
    assert_eq!(registros.len(), 5);
    let ana_id: i64 = sqlx::query_scalar("SELECT id FROM usuarios WHERE login = 'ana'")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    assert!(registros.iter().all(|r| r.0 == ana_id));
    assert_eq!(registros[0].1, json!({ "campo": "conteudo" }));
    assert_eq!(registros[3].1, json!({ "campo": "rotulo" }));
    let vazou: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM auditoria a WHERE acao = 'texto.barrado' AND a::text ILIKE '%ab:12%'",
    )
    .fetch_one(&a.raiz)
    .await
    .unwrap();
    assert_eq!(vazou, 0);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn chave_de_formato_conhecido_e_barrada_sem_contar_como_palpite() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    let id = ana.doc("pagina", "limpo").await;
    let chave = format!("sk-{}", "a8Kd03LmQz7RtY2vWx5BnC1pHs9GfJ4e");
    let criar = |titulo: &str, texto: &str, resumo: &str| json!({ "tipo": "doc", "canal_id": 1, "titulo": titulo, "conteudo": texto, "resumo": resumo });
    let revisoes = format!("/documentos/{id}/revisoes");
    // Mais recusas que o limite de palpites: nenhuma vira 429.
    for (rota, corpo, campo) in [
        ("/documentos", criar(&chave, "x", ""), "titulo"),
        ("/documentos", criar("t", &chave, ""), "conteudo"),
        ("/documentos", criar("t", "x", &chave), "resumo"),
        (
            "/documentos",
            criar("t", &format!("```\n{chave}\n```"), ""),
            "conteudo",
        ),
        (
            revisoes.as_str(),
            json!({ "base_numero": 1, "titulo": "t", "conteudo": chave }),
            "conteudo",
        ),
        (
            "/categorias",
            json!({ "nome": chave, "pai_id": 1, "grupo_leitura": null }),
            "nome",
        ),
        (
            "/segredos",
            json!({ "rotulo": chave, "tipo": "senha", "grupo_leitura": "rede", "valor": "outro-valor-longo" }),
            "rotulo",
        ),
    ] {
        let (status, v, _) = ana.pedir("POST", rota, Some(corpo)).await;
        assert_eq!(status, 422, "{rota} {campo}");
        assert_eq!(
            (&v["campo"], &v["motivo"]),
            (&json!(campo), &json!("chave"))
        );
        assert!(!v.to_string().contains(&chave));
    }
    assert_eq!(
        ana.status("POST", "/documentos", criar("t", "limpo", ""))
            .await,
        201
    );
    let mut equipe = criar("t", "||outra-senha||", "");
    equipe["grupo_segredo"] = chave.clone().into();
    let (status, v, _) = ana.pedir("POST", "/documentos", Some(equipe)).await;
    assert_eq!((status.as_u16(), &v["motivo"]), (422, &json!("chave")));
    // Entre barras ela vai para o cofre, como qualquer senha.
    let mut oculta = criar("t2", &format!("Chave: ||{chave}||"), "");
    oculta["grupo_segredo"] = "rede".into();
    assert_eq!(ana.status("POST", "/documentos", oculta).await, 201);

    let (barrados, vazou): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE detalhes->>'motivo' = 'chave'),
                count(*) FILTER (WHERE strpos(a::text, $1) > 0) FROM auditoria a WHERE acao = 'texto.barrado'",
    )
    .bind(&chave)
    .fetch_one(&a.raiz)
    .await
    .unwrap();
    assert_eq!((barrados, vazou), (6, 0));
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn palpites_simultaneos_nao_furam_o_limite() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    ana.segredo("rede", "Ab:12=xy").await;
    let pedidos: Vec<_> = (0..20)
        .map(|_| {
            let ana = ana.clone();
            tokio::spawn(async move {
                ana.status(
                    "POST",
                    "/documentos",
                    json!({ "tipo": "doc", "canal_id": 1, "titulo": "t", "conteudo": "Ab:12=xy" }),
                )
                .await
            })
        })
        .collect();
    let mut recusas = 0;
    for p in pedidos {
        match p.await.unwrap().as_u16() {
            422 => recusas += 1,
            429 => {}
            outro => panic!("{outro}"),
        }
    }
    assert_eq!(recusas, 5);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn cadastrar_ou_trocar_senha_diz_onde_ela_ja_esta_escrita() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    let primeiro = ana.doc("um", "era Senha-Antiga-1 aqui").await;
    let editar = |base: i64, resumo: &str| json!({ "base_numero": base, "titulo": "um", "conteudo": "limpo", "resumo": resumo });
    let rota = format!("/documentos/{primeiro}/revisoes");
    assert_eq!(ana.status("POST", &rota, editar(1, "tirei")).await, 201);
    assert_eq!(
        ana.status("POST", &rota, editar(2, "nota: senha-antiga-1"))
            .await,
        201
    );
    let segundo = ana.doc("Nova-Senha-2", "x").await;

    let corpo = json!({ "rotulo": "sw", "tipo": "senha", "grupo_leitura": "rede", "valor": "Senha-Antiga-1" });
    let (status, v, _) = ana.pedir("POST", "/segredos", Some(corpo)).await;
    assert_eq!(status, 201);
    assert_eq!(
        v["encontrada_em"],
        json!([{ "documento_id": primeiro, "numeros": [1, 3] }])
    );
    assert!(!v.to_string().to_lowercase().contains("senha-antiga"));

    let rota = format!("/segredos/{}/valor", v["id"].as_str().unwrap());
    let (status, v, _) = ana
        .pedir("PUT", &rota, Some(json!({ "valor": "Nova-Senha-2" })))
        .await;
    assert_eq!(status, 200);
    assert_eq!(
        v["encontrada_em"],
        json!([{ "documento_id": segundo, "numeros": [1] }])
    );
    assert!(!v.to_string().to_lowercase().contains("nova-senha"));
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn config_e_publica_e_so_diz_o_que_esta_ligado() {
    for (cofre_url, cofre) in [(None, true), (Some("http://127.0.0.1:1"), false)] {
        let a = ambiente_com(cofre_url).await;
        let ninguem = Cliente {
            app: a.app.clone(),
            cookie: None,
            csrf: None,
        };
        let (status, v, _) = ninguem.pedir("GET", "/config", None).await;
        assert_eq!(status, 200);
        assert_eq!(
            v,
            json!({ "ad": true, "cofre": cofre, "aberto": false, "primeiro_acesso": false, "codigo": false })
        );
    }
}

/// Cria grupo ou canal pela API e devolve o id.
async fn criar(quem: &Cliente, rota: &str, mut corpo: Value) -> i64 {
    let (mut status, mut v, _) = quem.pedir("POST", rota, Some(corpo.clone())).await;
    // Criar com "quem vê" mostra quem passa a ver e pede para confirmar.
    if status == 409 {
        corpo["previa"] = v["previa"]["previa"].clone();
        (status, v, _) = quem.pedir("POST", rota, Some(corpo)).await;
    }
    assert_eq!(status, 201, "{rota}: {v}");
    v["id"].as_i64().unwrap()
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn matriz_quem_esta_fora_nao_ve_nada_do_canal_restrito() {
    let a = ambiente().await;
    let local = Cliente::local(&a).await;
    assert_eq!(local.confirmar(SENHA_LOCAL).await, 204);
    let ana = Cliente::ad(&a, "ana").await; // grupos equipe e rede

    let fechada = criar(
        &local,
        "/categorias",
        json!({ "nome": "Isca grupo", "grupo_leitura": "rede" }),
    )
    .await;
    let aberta = criar(
        &local,
        "/categorias",
        json!({ "nome": "Aberta", "grupo_leitura": null }),
    )
    .await;
    // Canal sem grupo próprio dentro de grupo restrito (herda), e canal restrito em grupo aberto.
    let herda = criar(
        &local,
        "/canais",
        json!({ "categoria_id": fechada, "nome": "isca-herda", "grupo_leitura": null }),
    )
    .await;
    let proprio = criar(
        &local,
        "/canais",
        json!({ "categoria_id": aberta, "nome": "isca-proprio", "grupo_leitura": "rede" }),
    )
    .await;

    let mut docs = Vec::new();
    for canal in [herda, proprio] {
        let corpo = json!({ "tipo": "registro", "canal_id": canal, "titulo": format!("isca titulo {canal}"),
            "conteudo": "isca no texto\nSenha: ||Valor-isca-9999||", "resumo": "isca motivo",
            "grupo_segredo": "rede" });
        let (status, v, _) = ana.pedir("POST", "/documentos", Some(corpo)).await;
        assert_eq!(status, 201, "{v}");
        let id = v["id"].as_i64().unwrap();
        let segredo = v["segredos"][0]["id"].as_str().unwrap().to_string();
        let edicao = json!({ "base_numero": 1, "titulo": format!("isca titulo {canal}"), "conteudo": "isca editado" });
        assert_eq!(
            ana.status("POST", &format!("/documentos/{id}/revisoes"), edicao)
                .await,
            201
        );
        docs.push((canal, id, segredo));
    }
    // Segredo avulso com rótulo marcado, revelado e de autor depois desativado.
    assert_eq!(ana.confirmar("senha-ana").await, 204);
    assert_eq!(ana.revelar(&docs[0].2).await.0, 200);

    // Controle: quem pode ver, vê a isca.
    for rota in ["/canais", "/documentos", "/feed", "/segredos", "/auditoria"] {
        assert!(
            local
                .get(rota)
                .await
                .to_string()
                .to_lowercase()
                .contains("isca"),
            "{rota}"
        );
    }

    let beto = Cliente::ad(&a, "beto").await;
    let chefe = Cliente::ad(&a, "chefe").await;
    assert_eq!(chefe.confirmar("senha-chefe").await, 204); // administrador fora do grupo
    sqlx::query(
        "SELECT definir_usuario_ativo(id, false, 'teste') FROM usuarios WHERE login = 'ana'",
    )
    .execute(&a.raiz)
    .await
    .unwrap();

    // Link para documento invisível fica sem destino, mesmo com o título certo.
    let ligacao = json!({ "tipo": "doc", "canal_id": 1, "titulo": "aberto", "conteudo": format!("[[isca titulo {herda}]]") });
    let (_, v, _) = beto.pedir("POST", "/documentos", Some(ligacao)).await;
    let aberto = v["id"].as_i64().unwrap();
    assert_eq!(
        beto.get(&format!("/documentos/{aberto}")).await["links"][0]["destino_id"],
        Value::Null
    );

    // (método, rota declarada, caminho pedido, corpo, se mira algo restrito)
    let mut casos: Vec<(&str, &str, String, Option<Value>, bool)> = Vec::new();
    let mut caso = |m, r, c: String, corpo, alvo| casos.push((m, r, c, corpo, alvo));
    for (metodo, rota) in [
        ("get", "/config"),
        ("get", "/sessao"),
        ("get", "/feed"),
        ("get", "/auditoria"),
        ("get", "/usuarios"),
        ("get", "/canais"),
        ("get", "/documentos"),
        ("get", "/segredos"),
    ] {
        caso(metodo, rota, rota.to_string(), None, false);
    }
    caso("get", "/memoria/mapa", "/memoria/mapa".into(), None, false);
    let perguntas = json!({ "perguntas": ["isca no texto"] });
    let rota = "/memoria/lembrar";
    caso("post", rota, rota.into(), Some(perguntas), false);
    let caminho = "/memoria/abrir?ref=isca".to_string();
    caso("get", "/memoria/abrir", caminho, None, false);
    caso(
        "get",
        "/documentos",
        "/documentos?q=isca".into(),
        None,
        false,
    );
    caso(
        "get",
        "/auditoria",
        "/auditoria?limite=200".into(),
        None,
        false,
    );
    for (metodo, rota) in [("post", "/sessao"), ("post", "/sessao/local")] {
        caso(
            metodo,
            rota,
            rota.to_string(),
            Some(json!({ "login": "beto", "senha": "errada" })),
            false,
        );
    }
    caso(
        "post",
        "/sessao/confirmar",
        "/sessao/confirmar".into(),
        Some(json!({ "senha": "errada" })),
        false,
    );
    caso(
        "post",
        "/categorias",
        "/categorias".into(),
        Some(json!({ "nome": "Aberta", "grupo_leitura": null })),
        false,
    );
    caso(
        "put",
        "/categorias/{id}",
        format!("/categorias/{fechada}"),
        Some(json!({ "nome": "x", "grupo_leitura": null })),
        true,
    );
    caso(
        "post",
        "/canais",
        "/canais".into(),
        Some(json!({ "categoria_id": fechada, "nome": "x", "grupo_leitura": null })),
        true,
    );
    caso(
        "delete",
        "/categorias/{id}",
        format!("/categorias/{fechada}"),
        None,
        true,
    );
    caso(
        "put",
        "/canais/{id}",
        format!("/canais/{proprio}"),
        Some(json!({ "categoria_id": aberta, "nome": "x", "grupo_leitura": null })),
        true,
    );
    for (canal, id, segredo) in &docs {
        caso(
            "get",
            "/canais/{id}/informacoes",
            format!("/canais/{canal}/informacoes"),
            None,
            true,
        );
        caso(
            "get",
            "/documentos",
            format!("/documentos?canal={canal}"),
            None,
            false,
        );
        caso(
            "post",
            "/documentos",
            "/documentos".into(),
            Some(json!({ "tipo": "doc", "canal_id": canal, "titulo": "t", "conteudo": "c" })),
            true,
        );
        for sufixo in ["", "/revisoes", "/revisoes/1", "/diff?de=1&ate=2"] {
            let declarada = match sufixo {
                "" => "/documentos/{id}",
                "/revisoes" => "/documentos/{id}/revisoes",
                "/revisoes/1" => "/documentos/{id}/revisoes/{numero}",
                _ => "/documentos/{id}/diff",
            };
            caso(
                "get",
                declarada,
                format!("/documentos/{id}{sufixo}"),
                None,
                true,
            );
        }
        caso(
            "post",
            "/documentos/{id}/revisoes",
            format!("/documentos/{id}/revisoes"),
            Some(json!({ "base_numero": 2, "titulo": "t", "conteudo": "c" })),
            true,
        );
        caso(
            "post",
            "/documentos/{id}/restaurar",
            format!("/documentos/{id}/restaurar"),
            Some(json!({ "numero": 1, "base_numero": 2 })),
            true,
        );
        caso(
            "put",
            "/documentos/{id}/arquivado",
            format!("/documentos/{id}/arquivado"),
            Some(json!({ "arquivado": true })),
            true,
        );
        caso(
            "put",
            "/documentos/{id}/canal",
            format!("/documentos/{id}/canal"),
            Some(json!({ "canal_id": 1 })),
            true,
        );
        caso(
            "put",
            "/documentos/{id}/canal",
            format!("/documentos/{aberto}/canal"),
            Some(json!({ "canal_id": canal })),
            true,
        );
        caso(
            "put",
            "/segredos/{id}/valor",
            format!("/segredos/{segredo}/valor"),
            Some(json!({ "valor": "Qualquer-Coisa-1" })),
            true,
        );
        caso(
            "post",
            "/segredos/{id}/revelar",
            format!("/segredos/{segredo}/revelar"),
            None,
            true,
        );
    }
    let guardada = json!({ "canal": herda, "titulo": "t", "texto": "c", "descricao": "d",
                           "tipo": "fato" });
    let rota = "/memoria/guardar";
    caso("post", rota, rota.into(), Some(guardada), true);
    // Permissões: quem está fora do canal não lê nem muda as listas dele. Onde o Administrador
    // pode por contrato (contas, papéis, equipes, quem revela), o alvo não existe.
    for (metodo, rota, caminho) in [
        (
            "get",
            "/categorias/{id}/acessos",
            format!("/categorias/{fechada}/acessos"),
        ),
        (
            "put",
            "/categorias/{id}/acessos",
            format!("/categorias/{fechada}/acessos"),
        ),
        (
            "get",
            "/canais/{id}/acessos",
            format!("/canais/{proprio}/acessos"),
        ),
        (
            "put",
            "/canais/{id}/acessos",
            format!("/canais/{proprio}/acessos"),
        ),
    ] {
        let corpo = (metodo == "put").then(|| json!({ "itens": [] }));
        caso(metodo, rota, caminho, corpo, true);
    }
    for (metodo, rota, corpo) in [
        ("post", "/importacoes", json!({})),
        ("get", "/importacoes/{id}", Value::Null),
        ("delete", "/importacoes/{id}", Value::Null),
        (
            "post",
            "/importacoes/{id}/aplicar",
            json!({ "grupo": "g", "canal": "c", "capitulos": [] }),
        ),
        ("post", "/anexos", json!({})),
        ("get", "/anexos/{id}", Value::Null),
        ("delete", "/anexos/{id}", json!({"motivo": "teste"})),
        ("post", "/contas", json!({ "login": "ana", "nome": "" })),
        ("post", "/contas/{id}/senha", json!({})),
        ("put", "/contas/{id}/ativa", json!({ "ativa": false })),
        ("get", "/equipes", Value::Null),
        ("post", "/equipes", json!({ "nome": "" })),
        (
            "put",
            "/equipes/{id}",
            json!({ "membros": [], "responsaveis": [] }),
        ),
        ("delete", "/equipes/{id}", Value::Null),
        ("get", "/papeis", Value::Null),
        ("post", "/papeis", json!({ "nome": "", "poderes": [] })),
        ("put", "/papeis/{id}", json!({ "nome": "x", "poderes": [] })),
        ("get", "/auditoria/pessoas", Value::Null),
        ("get", "/auditoria/sistema", Value::Null),
        ("get", "/auditoria/integridade", Value::Null),
        ("post", "/auditoria/csv", json!({})),
        ("get", "/avisos", Value::Null),
        ("get", "/ad/grupos/{id}", Value::Null),
        ("get", "/segredos/{id}/reveladores", Value::Null),
        (
            "put",
            "/segredos/{id}/reveladores",
            json!({ "usuarios": [], "equipes": [] }),
        ),
    ] {
        let corpo = (metodo != "get").then_some(corpo);
        caso(metodo, rota, rota.replace("{id}", "999999"), corpo, false);
    }

    // Cadastrar um valor que só existe no canal restrito conta que existe, sem dizer onde.
    caso(
        "post",
        "/segredos",
        "/segredos".into(),
        Some(
            json!({ "rotulo": "r", "tipo": "senha", "grupo_leitura": "equipe", "valor": "isca no texto" }),
        ),
        false,
    );
    // Sem sessão e só em instalação nova ou em `none`: aqui as duas são 404.
    for rota in ["/primeiro-acesso", "/sessao/aberta"] {
        let corpo = json!({ "nome": "x", "login": "x", "senha": "uma senha bem comprida" });
        caso("post", rota, rota.into(), Some(corpo), true);
    }
    caso("delete", "/sessao", "/sessao".into(), None, false);
    for (metodo, rota, corpo) in [
        ("get", "/exportar", Value::Null),
        ("get", "/tokens", Value::Null),
        (
            "post",
            "/tokens",
            json!({ "nome": "t", "quem": "programa", "escopos": ["humanos:ler"] }),
        ),
        ("delete", "/tokens/{id}", Value::Null),
        ("get", "/ia", Value::Null),
        (
            "put",
            "/ia/chaves",
            json!({ "le_humanos": false, "escreve": true, "canais": [] }),
        ),
        ("put", "/ia/{id}", json!({ "ativa": false })),
        (
            "post",
            "/ia/{id}/arquivar",
            json!({ "de": "2020-01-01", "ate": "2020-01-02" }),
        ),
        ("get", "/sessoes", Value::Null),
        ("delete", "/sessoes", Value::Null),
        ("delete", "/sessoes/{id}", Value::Null),
    ] {
        let corpo = (metodo != "get").then_some(corpo);
        caso(metodo, rota, rota.replace("{id}", "999999"), corpo, false);
    }
    let troca = json!({ "atual": "x", "nova": "uma senha bem comprida" });
    caso(
        "post",
        "/sessao/senha",
        "/sessao/senha".into(),
        Some(troca),
        false,
    );

    for (metodo, rota) in crate::ROTAS {
        assert!(
            casos.iter().any(|c| c.0 == *metodo && c.1 == *rota),
            "rota sem linha na matriz: {metodo} {rota}"
        );
    }

    // Aberta já aqui: os casos abaixo erram senhas do beto até o limite de tentativas.
    let beto_ia = Cliente::ad(&a, "beto").await;
    // O documento "aberto" tem no corpo, escrito por quem pode, a ligação com o título. Na busca,
    // ela vem no trecho, sem colchetes e com o termo marcado.
    let sem_ligacao = |v: &Value| {
        v.to_string()
            .to_lowercase()
            .replace(&format!("[[isca titulo {herda}]]"), "")
            .replace(
                &format!(r#""trecho":"\u0001isca\u0002 titulo {herda}""#),
                "",
            )
    };
    for quem in [&beto, &chefe] {
        for (metodo, _, caminho, corpo, alvo) in &casos {
            let (status, v, _) = quem
                .pedir(&metodo.to_uppercase(), caminho, corpo.clone())
                .await;
            let resposta = sem_ligacao(&v);
            assert!(!resposta.contains("isca"), "{metodo} {caminho}: {resposta}");
            if *alvo {
                // 428 vem antes de olhar o alvo: igual para o que existe e o que não existe.
                assert!(
                    matches!(status.as_u16(), 403 | 404 | 428),
                    "{metodo} {caminho}: {status}"
                );
            }
        }
    }
    // Espaço IA: quem não é administrador não encontra nada dele em rota nenhuma.
    let (grupo_ia, canal_ia) = espaco_ia(&local, "isca-ia").await;
    let corpo = json!({ "tipo": "registro", "canal_id": canal_ia, "titulo": "isca titulo ia",
        "conteudo": "isca da ia\nSenha: ||Valor-isca-ia-99||", "resumo": "isca motivo" });
    let (status, v, _) = local.pedir("POST", "/documentos", Some(corpo)).await;
    assert_eq!(status, 201, "{v}");
    let (id, segredo) = (v["id"].as_i64().unwrap(), v["segredos"][0]["id"].clone());
    let segredo = segredo.as_str().unwrap();
    let edicao =
        json!({ "base_numero": 1, "titulo": "isca titulo ia", "conteudo": "isca editado" });
    let rota = format!("/documentos/{id}/revisoes");
    assert_eq!(local.status("POST", &rota, edicao.clone()).await, 201);
    for rota in ["/canais", "/documentos", "/feed", "/segredos", "/auditoria"] {
        let visto = local.get(rota).await.to_string();
        assert!(
            visto.contains("isca titulo ia") || visto.contains("isca-ia"),
            "{rota}"
        );
    }
    let fora: Vec<(&str, String, Option<Value>)> = vec![
        ("get", format!("/canais/{canal_ia}/informacoes"), None),
        ("get", format!("/documentos?canal={canal_ia}"), None),
        ("get", "/documentos?q=isca".into(), None),
        ("get", format!("/documentos/{id}"), None),
        ("get", format!("/documentos/{id}/revisoes"), None),
        ("get", format!("/documentos/{id}/revisoes/1"), None),
        ("get", format!("/documentos/{id}/diff?de=1&ate=2"), None),
        (
            "post",
            "/documentos".into(),
            Some(json!({ "tipo": "doc", "canal_id": canal_ia, "titulo": "t", "conteudo": "c" })),
        ),
        ("post", rota, Some(edicao)),
        (
            "post",
            format!("/documentos/{id}/restaurar"),
            Some(json!({ "numero": 1, "base_numero": 2 })),
        ),
        (
            "put",
            format!("/documentos/{id}/arquivado"),
            Some(json!({ "arquivado": true })),
        ),
        (
            "put",
            format!("/documentos/{id}/canal"),
            Some(json!({ "canal_id": 1 })),
        ),
        (
            "put",
            format!("/documentos/{aberto}/canal"),
            Some(json!({ "canal_id": canal_ia })),
        ),
        (
            "put",
            format!("/segredos/{segredo}/valor"),
            Some(json!({ "valor": "Qualquer-Coisa-2" })),
        ),
        ("post", format!("/segredos/{segredo}/revelar"), None),
        (
            "put",
            format!("/categorias/{grupo_ia}"),
            Some(json!({ "nome": "x", "grupo_leitura": null })),
        ),
        (
            "put",
            format!("/canais/{canal_ia}"),
            Some(json!({ "categoria_id": grupo_ia, "nome": "x", "grupo_leitura": null })),
        ),
        (
            "post",
            "/canais".into(),
            Some(json!({ "categoria_id": grupo_ia, "nome": "x", "grupo_leitura": null })),
        ),
    ];
    for (metodo, caminho, corpo) in &fora {
        let (status, v, _) = beto_ia
            .pedir(&metodo.to_uppercase(), caminho, corpo.clone())
            .await;
        let resposta = sem_ligacao(&v);
        assert!(!resposta.contains("isca"), "{metodo} {caminho}: {resposta}");
        let busca = caminho.starts_with("/documentos?");
        assert!(
            busca || matches!(status.as_u16(), 403 | 404),
            "{metodo} {caminho}: {status}"
        );
    }
    for (metodo, _, caminho, corpo, _) in &casos {
        let (_, v, _) = beto_ia
            .pedir(&metodo.to_uppercase(), caminho, corpo.clone())
            .await;
        let resposta = sem_ligacao(&v);
        assert!(
            !resposta.contains("isca") && !resposta.contains("\"espaco\":\"ia\""),
            "{metodo} {caminho}: {resposta}"
        );
    }

    let ligados = local.get(&format!("/documentos/{aberto}")).await;
    assert_eq!(ligados["links"][0]["destino_id"], json!(docs[0].1));
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn senha_entre_barras_vai_para_o_cofre_antes_do_texto() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    let beto = Cliente::ad(&a, "beto").await;
    let novo = |conteudo: &str| json!({ "tipo": "registro", "canal_id": 1, "titulo": "Switch B", "conteudo": conteudo });

    // Canal aberto exige dizer quem vê.
    let (status, v, _) = ana
        .pedir("POST", "/documentos", Some(novo("PIN: ||4321||")))
        .await;
    assert_eq!(
        (status.as_u16(), v["campo"].as_str()),
        (422, Some("grupo_segredo"))
    );
    let mut corpo = novo("Login: ana\nSenha: ||Ab:12=xy||\nPIN: ||4321||");
    corpo["grupo_segredo"] = "rede".into();
    assert_eq!(beto.status("POST", "/documentos", corpo.clone()).await, 403);
    let (status, v, _) = ana.pedir("POST", "/documentos", Some(corpo)).await;
    assert_eq!(status, 201, "{v}");
    let id = v["id"].as_i64().unwrap();
    let senha = v["segredos"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(v["segredos"][0]["protegida"], true);
    assert_eq!(v["segredos"][1]["protegida"], false, "PIN curto");

    let doc = ana.get(&format!("/documentos/{id}")).await;
    let pin = v["segredos"][1]["id"].as_str().unwrap();
    assert_eq!(
        doc["conteudo"],
        format!("Login: ana\nSenha: {{{{secret:{senha}}}}}\nPIN: {{{{secret:{pin}}}}}")
    );
    let lista = ana.get("/segredos").await;
    assert!(
        lista.to_string().contains("Senha · Switch B")
            && lista.to_string().contains("PIN · Switch B")
    );
    assert_eq!(ana.confirmar("senha-ana").await, 204);
    assert_eq!(ana.revelar(&senha).await.1["valor"], "Ab:12=xy");

    // O valor não está em lugar nenhum do banco.
    let vazou: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM revisoes r WHERE r::text LIKE '%Ab:12%' OR r::text LIKE '%4321%')
              + (SELECT count(*) FROM auditoria x WHERE x.detalhes::text LIKE '%Ab:12%' OR x.detalhes::text LIKE '%4321%')
              + (SELECT count(*) FROM segredos s WHERE s.rotulo LIKE '%Ab:12%')",
    )
    .fetch_one(&a.raiz)
    .await
    .unwrap();
    assert_eq!(vazou, 0);

    // Edição também; o mesmo valor fora das barras, barra sem par e título são recusados.
    let rota = format!("/documentos/{id}/revisoes");
    let editar = |titulo: &str, conteudo: &str| json!({ "base_numero": 1, "titulo": titulo, "conteudo": conteudo, "grupo_segredo": "rede" });
    for (titulo, conteudo) in [
        ("t", "Nova: ||Qwerty-77|| repetida Qwerty-77"),
        ("t", "Nova: ||Qwerty-77"),
        ("senha ||x||", "c"),
    ] {
        let (status, v, _) = ana
            .pedir("POST", &rota, Some(editar(titulo, conteudo)))
            .await;
        assert_eq!(status, 422, "{conteudo}");
        assert!(!v.to_string().contains("Qwerty"));
    }
    assert_eq!(
        ana.status("POST", &rota, editar("t", "Nova: ||Qwerty-77||"))
            .await,
        201
    );
    // Conflito não deixa segredo órfão no banco.
    assert_eq!(
        ana.status("POST", &rota, editar("t", "Outra: ||Zxcvb-88||"))
            .await,
        409
    );
    assert_eq!(
        ana.get("/segredos").await["itens"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn sem_cofre_o_salvamento_com_senha_e_recusado() {
    let a = ambiente_com(Some("http://127.0.0.1:1")).await;
    let ana = Cliente::ad(&a, "ana").await;
    let corpo = json!({ "tipo": "registro", "canal_id": 1, "titulo": "t", "conteudo": "Senha: ||Ab:12=xy||", "grupo_segredo": "rede" });
    let (status, v, _) = ana.pedir("POST", "/documentos", Some(corpo)).await;
    assert_eq!(status, 503);
    assert!(
        v["erro"].as_str().unwrap().contains("nada foi salvo"),
        "{v}"
    );
    assert!(
        ana.get("/documentos").await["itens"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn informacoes_do_canal_em_ordem_de_criacao_e_mover() {
    let a = ambiente().await;
    let local = Cliente::local(&a).await;
    assert_eq!(local.confirmar(SENHA_LOCAL).await, 204);
    let ana = Cliente::ad(&a, "ana").await;
    let primeiro = ana.doc("z primeiro", "um").await;
    let segundo = ana.doc("a segundo", "dois\ncom quebra").await;
    let edicao = json!({ "base_numero": 1, "titulo": "z primeiro", "conteudo": "um editado" });
    assert_eq!(
        local
            .status("POST", &format!("/documentos/{primeiro}/revisoes"), edicao)
            .await,
        201
    );

    let v = ana.get("/canais/1/informacoes").await;
    let itens = v["itens"].as_array().unwrap();
    assert_eq!(
        (itens[0]["id"].as_i64(), itens[1]["id"].as_i64()),
        (Some(primeiro), Some(segundo))
    );
    assert_eq!(itens[0]["autor"]["login"], "ana");
    assert_eq!(itens[0]["editor"]["login"], "local");
    assert_eq!(v["mais"], false);
    let v = ana
        .get(&format!("/canais/1/informacoes?antes={segundo}&limite=1"))
        .await;
    assert_eq!(v["itens"][0]["id"], primeiro);

    let canais = ana.get("/canais").await;
    assert_eq!(canais["categorias"][0]["canais"][0]["informacoes"], 2);

    // Só administrador mexe em grupo e canal; esquecer quem vê não abre nada.
    let novo = json!({ "categoria_id": 1, "nome": "x", "grupo_leitura": null });
    assert_eq!(ana.status("POST", "/canais", novo).await, 403);
    assert_eq!(
        local
            .status("POST", "/canais", json!({ "categoria_id": 1, "nome": "x" }))
            .await,
        400
    );
    let destino = criar(
        &local,
        "/canais",
        json!({ "categoria_id": 1, "nome": "destino", "grupo_leitura": null }),
    )
    .await;
    let repetido = json!({ "categoria_id": 1, "nome": "DESTINO", "grupo_leitura": null });
    assert_eq!(local.status("POST", "/canais", repetido).await, 422);
    assert_eq!(
        ana.status(
            "PUT",
            &format!("/documentos/{segundo}/canal"),
            json!({ "canal_id": destino })
        )
        .await,
        204
    );
    assert_eq!(
        ana.get(&format!("/canais/{destino}/informacoes")).await["itens"][0]["id"],
        segundo
    );
    let arquivar =
        json!({ "categoria_id": 1, "nome": "destino", "grupo_leitura": null, "arquivado": true });
    assert_eq!(
        local
            .status("PUT", &format!("/canais/{destino}"), arquivar)
            .await,
        204
    );
    let corpo = json!({ "tipo": "doc", "canal_id": destino, "titulo": "t", "conteudo": "c" });
    assert_eq!(ana.status("POST", "/documentos", corpo).await, 422);
    let auditadas: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT acao FROM auditoria WHERE acao LIKE 'canal.%' OR acao = 'documento.movido' ORDER BY 1",
    )
    .fetch_all(&a.raiz)
    .await
    .unwrap();
    assert_eq!(
        auditadas,
        ["canal.alterado", "canal.criado", "documento.movido"]
    );
}

/// Outra API sobre o mesmo banco, com o cofre noutro endereço.
fn com_cofre(a: &Ambiente, url: &str) -> Ambiente {
    let credencial = std::env::temp_dir().join(format!("credencial-{}", std::process::id()));
    std::fs::write(&credencial, "credencial").unwrap();
    let estado = Arc::new(Estado::novo(Config {
        pool: a.estado.cfg.pool.clone(),
        cofre: Cofre::novo(url, credencial.clone(), credencial),
        diretorio: None,
        local: a.estado.cfg.local.as_ref().map(|c| ContaLocal {
            login: c.login.clone(),
            hash: c.hash.clone(),
        }),
        chave_hmac: a.estado.cfg.chave_hmac.clone(),
        grupo_acesso: "equipe".into(),
        grupo_admin: "equipe-admin".into(),
        modo: crate::identidade::Modo::Both,
        endereco: crate::identidade::Endereco::ler(
            "127.0.0.1",
            "localhost",
            "",
            crate::identidade::Modo::Both,
        )
        .unwrap(),
        codigo: None,
        modelo: None,
        conversor: String::new(),
        livro_max: 0,
    }));
    Ambiente {
        app: crate::app(estado.clone(), &std::env::temp_dir()),
        estado,
        ad: a.ad.clone(),
        raiz: a.raiz.clone(),
    }
}

/// Outra API sobre o mesmo banco, como depois de `infra/conta-local.sh` reiniciar o serviço.
fn com_outro_arquivo(a: &Ambiente, senha: &str) -> Ambiente {
    let estado = Arc::new(Estado::novo(Config {
        pool: a.estado.cfg.pool.clone(),
        cofre: Cofre::novo(String::new(), PathBuf::new(), PathBuf::new()),
        diretorio: None,
        local: Some(ContaLocal {
            login: "local".into(),
            hash: crate::sessao::hash_senha(senha).unwrap(),
        }),
        chave_hmac: a.estado.cfg.chave_hmac.clone(),
        grupo_acesso: "equipe".into(),
        grupo_admin: "equipe-admin".into(),
        modo: crate::identidade::Modo::Both,
        endereco: crate::identidade::Endereco::ler(
            "127.0.0.1",
            "localhost",
            "",
            crate::identidade::Modo::Both,
        )
        .unwrap(),
        codigo: None,
        modelo: None,
        conversor: String::new(),
        livro_max: 0,
    }));
    Ambiente {
        app: crate::app(estado.clone(), &std::env::temp_dir()),
        estado,
        ad: a.ad.clone(),
        raiz: a.raiz.clone(),
    }
}

async fn trocar(c: &Cliente, atual: &str, nova: &str) -> (StatusCode, Value) {
    let corpo = json!({ "atual": atual, "nova": nova });
    let (status, v, _) = c.pedir("POST", "/sessao/senha", Some(corpo)).await;
    (status, v)
}

async fn entra(a: &Ambiente, senha: &str) -> Result<(), StatusCode> {
    Cliente::entrar(a, "/sessao/local", "local", senha)
        .await
        .map(|_| ())
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn trocar_a_senha_da_conta_local() {
    const NOVA: &str = "outra senha da conta local";
    let a = ambiente().await;
    let eu = Cliente::local(&a).await;
    let outra = Cliente::local(&a).await;
    let ana = Cliente::ad(&a, "ana").await;

    // Recusas que não trocam nada.
    for (atual, nova, campo) in [
        (SENHA_LOCAL, "curta", "nova"),
        (SENHA_LOCAL, SENHA_LOCAL, "nova"),
        ("senha errada", NOVA, "atual"),
    ] {
        let (status, v) = trocar(&eu, atual, nova).await;
        assert_eq!(
            (status.as_u16(), v["campo"].as_str()),
            (422, Some(campo)),
            "{v}"
        );
    }
    let (status, v) = trocar(&ana, "senha-ana", NOVA).await;
    assert_eq!(status, 422);
    assert!(v["erro"].as_str().unwrap().contains("AD"), "{v}");
    let mut sem_csrf = eu.clone();
    sem_csrf.csrf = None;
    assert_eq!(trocar(&sem_csrf, SENHA_LOCAL, NOVA).await.0, 403);
    assert_eq!(entra(&a, SENHA_LOCAL).await, Ok(()));

    let (status, v) = trocar(&eu, SENHA_LOCAL, NOVA).await;
    assert_eq!(status, 204, "{v}");
    assert_eq!(entra(&a, SENHA_LOCAL).await, Err(StatusCode::UNAUTHORIZED));
    assert_eq!(entra(&a, NOVA).await, Ok(()));
    // A sessão que trocou continua; as outras da conta caem, as de outras pessoas não.
    assert_eq!(eu.pedir("GET", "/sessao", None).await.0, 200);
    assert_eq!(outra.pedir("GET", "/sessao", None).await.0, 401);
    assert_eq!(ana.pedir("GET", "/sessao", None).await.0, 200);
    assert_eq!(eu.confirmar(SENHA_LOCAL).await, 401);
    assert_eq!(eu.confirmar(NOVA).await, 204);

    let trilha = eu.get("/auditoria").await.to_string();
    assert!(trilha.contains("senha.trocada"), "{trilha}");
    for proibido in ["argon2", SENHA_LOCAL, NOVA] {
        assert!(!trilha.contains(proibido), "{proibido} na auditoria");
    }

    // Se o banco não responde pela senha trocada, ninguém entra pela do arquivo.
    sqlx::query("REVOKE SELECT ON senha_local FROM lastro_app")
        .execute(&a.raiz)
        .await
        .unwrap();
    for senha in [SENHA_LOCAL, NOVA] {
        assert_eq!(
            entra(&a, senha).await,
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        );
    }
    sqlx::query("GRANT SELECT ON senha_local TO lastro_app")
        .execute(&a.raiz)
        .await
        .unwrap();

    // Arquivo refeito para recuperar o acesso: ele volta a valer e a senha do banco não serve.
    let b = com_outro_arquivo(&a, "senha de recuperacao");
    assert_eq!(entra(&b, NOVA).await, Err(StatusCode::UNAUTHORIZED));
    assert_eq!(entra(&b, "senha de recuperacao").await, Ok(()));
    // E dali se troca de novo.
    let eu = Cliente::entrar(&b, "/sessao/local", "local", "senha de recuperacao")
        .await
        .unwrap();
    assert_eq!(trocar(&eu, "senha de recuperacao", NOVA).await.0, 204);
    assert_eq!(entra(&b, NOVA).await, Ok(()));
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn trocar_senha_conta_no_limite_de_tentativas() {
    let a = ambiente().await;
    let eu = Cliente::local(&a).await;
    for _ in 0..5 {
        assert_eq!(trocar(&eu, "errada", "outra senha comprida").await.0, 422);
    }
    assert_eq!(
        trocar(&eu, SENHA_LOCAL, "outra senha comprida").await.0,
        429
    );
    assert_eq!(
        entra(&a, SENHA_LOCAL).await,
        Err(StatusCode::TOO_MANY_REQUESTS)
    );
}

/// Grupo e canal no espaço IA, criados por um administrador. Devolve os dois ids.
async fn espaco_ia(admin: &Cliente, canal: &str) -> (i64, i64) {
    let corpo = json!({ "nome": format!("IA {canal}"), "espaco": "ia", "grupo_leitura": null });
    let grupo = criar(admin, "/categorias", corpo).await;
    let corpo = json!({ "categoria_id": grupo, "nome": canal, "grupo_leitura": null });
    (grupo, criar(admin, "/canais", corpo).await)
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn espaco_ia_so_para_administradores() {
    let a = ambiente().await;
    let chefe = Cliente::ad(&a, "chefe").await;
    assert_eq!(chefe.confirmar("senha-chefe").await, 204); // administrador fora de "rede"
    let ana = Cliente::ad(&a, "ana").await;
    let beto = Cliente::ad(&a, "beto").await;
    let restrito = json!({ "categoria_id": 1, "nome": "so-rede", "grupo_leitura": "rede" });
    let local = Cliente::local(&a).await;
    assert_eq!(local.confirmar(SENHA_LOCAL).await, 204);
    let restrito = criar(&local, "/canais", restrito).await;

    // Mesmo nome nos dois espaços pode; repetido no mesmo não.
    let geral = json!({ "nome": "Geral", "espaco": "ia", "grupo_leitura": null });
    let grupo = criar(&chefe, "/categorias", geral.clone()).await;
    assert_eq!(chefe.status("POST", "/categorias", geral).await, 422);
    let notas = json!({ "categoria_id": grupo, "nome": "notas", "grupo_leitura": null });
    let canal = criar(&chefe, "/canais", notas).await;

    // Sem "quem vê", sem troca de espaço e sem canal que atravesse.
    for (metodo, rota, corpo) in [
        (
            "POST",
            "/categorias".to_string(),
            json!({ "nome": "x", "espaco": "ia", "grupo_leitura": "rede" }),
        ),
        (
            "POST",
            "/categorias".to_string(),
            json!({ "nome": "x", "espaco": "outro", "grupo_leitura": null }),
        ),
        (
            "PUT",
            format!("/categorias/{grupo}"),
            json!({ "nome": "Geral", "grupo_leitura": "rede" }),
        ),
        (
            "PUT",
            format!("/categorias/{grupo}"),
            json!({ "nome": "Geral", "espaco": "humano", "grupo_leitura": null }),
        ),
        (
            "POST",
            "/canais".to_string(),
            json!({ "categoria_id": grupo, "nome": "y", "grupo_leitura": "rede" }),
        ),
        (
            "PUT",
            format!("/canais/{canal}"),
            json!({ "categoria_id": grupo, "nome": "notas", "grupo_leitura": "rede" }),
        ),
        (
            "PUT",
            format!("/canais/{canal}"),
            json!({ "categoria_id": 1, "nome": "notas", "grupo_leitura": null }),
        ),
        (
            "PUT",
            "/canais/1".to_string(),
            json!({ "categoria_id": grupo, "nome": "geral", "grupo_leitura": null }),
        ),
    ] {
        assert_eq!(
            chefe.status(metodo, &rota, corpo.clone()).await,
            422,
            "{metodo} {rota} {corpo}"
        );
    }

    // Senha nascida na IA é do grupo de administradores, sem perguntar.
    let corpo = json!({ "tipo": "doc", "canal_id": canal, "titulo": "Rascunho da IA",
        "conteudo": "Senha: ||Valor-da-ia-2026||", "grupo_segredo": "equipe" });
    let (status, v, _) = chefe.pedir("POST", "/documentos", Some(corpo)).await;
    assert_eq!(status, 201, "{v}");
    let id = v["id"].as_i64().unwrap();
    let segredos = chefe.get("/segredos").await;
    assert_eq!(segredos["itens"][0]["grupo_leitura"], "Administradores");
    // Senha nova numa edição segue a mesma regra, sem perguntar quem vê.
    let corpo = json!({ "base_numero": 1, "titulo": "Rascunho da IA",
        "conteudo": "PIN: ||Outro-da-ia-2026||" });
    let rota = format!("/documentos/{id}/revisoes");
    let (status, v, _) = chefe.pedir("POST", &rota, Some(corpo)).await;
    assert_eq!(status, 201, "{v}");
    let segredos = chefe.get("/segredos").await;
    assert!(
        segredos["itens"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["grupo_leitura"] == "Administradores"),
        "{segredos}"
    );

    // Administrador vê a IA inteira, e nem por isso o canal restrito do Humano.
    let visto = chefe.get("/canais").await.to_string();
    assert!(
        visto.contains("\"espaco\":\"ia\"") && !visto.contains("so-rede"),
        "{visto}"
    );
    let doc = chefe.get(&format!("/documentos/{id}")).await;
    assert_eq!(
        (doc["espaco"].as_str(), doc["estado_revisao"].as_str()),
        (Some("ia"), Some("nao_revisado"))
    );
    let rota = format!("/canais/{restrito}/informacoes");
    assert_eq!(chefe.pedir("GET", &rota, None).await.0, 404);

    // A lista de pessoas marca os administradores, só para administrador.
    let pessoas = chefe.get("/usuarios").await;
    for p in pessoas["itens"].as_array().unwrap() {
        let admin = p["login"] == "chefe";
        assert_eq!(p["administrador"], admin, "{p}");
    }
    assert!(
        !ana.get("/usuarios")
            .await
            .to_string()
            .contains("administrador")
    );

    // Mover muda quem vê, nos dois sentidos; para o Humano leva o histórico e registra o revisor.
    let mover = format!("/documentos/{id}/canal");
    let doc = format!("/documentos/{id}");
    assert_eq!(beto.pedir("GET", &doc, None).await.0, 404);
    let mut corpo = json!({ "canal_id": 1 });
    let (status, v, _) = chefe.pedir("PUT", &mover, Some(corpo.clone())).await;
    assert_eq!(status, 409, "{v}");
    corpo["previa"] = v["previa"]["previa"].clone();
    assert_eq!(chefe.status("PUT", &mover, corpo).await, 204);
    assert_eq!(beto.get(&format!("{doc}/revisoes/1")).await["numero"], 1);
    assert!(beto.get(&doc).await.get("estado_revisao").is_none());
    let estado = || async {
        sqlx::query_scalar::<_, String>("SELECT estado_revisao FROM documentos WHERE id = $1")
            .bind(id)
            .fetch_one(&a.raiz)
            .await
            .unwrap()
    };
    assert_eq!(estado().await, "revisado");
    let trilha = chefe.get("/auditoria?acao=documento.movido").await;
    assert_eq!(trilha["itens"][0]["ator"]["login"], "chefe");
    assert_eq!(trilha["itens"][0]["detalhes"]["revisado"], true);
    // A senha continua só de quem já podia ver.
    assert!(
        !beto
            .get("/segredos")
            .await
            .to_string()
            .contains("Administradores")
    );
    let mut corpo = json!({ "canal_id": canal });
    let (status, v, _) = chefe.pedir("PUT", &mover, Some(corpo.clone())).await;
    assert_eq!(status, 409, "{v}");
    corpo["previa"] = v["previa"]["previa"].clone();
    assert_eq!(chefe.status("PUT", &mover, corpo).await, 204);
    assert_eq!(beto.pedir("GET", &doc, None).await.0, 404);
    assert_eq!(estado().await, "nao_revisado");

    // Deixou de ser administrador no diretório: perde a IA com a sessão aberta.
    a.ad.mudar("chefe", |p| p.grupos.retain(|g| g != "equipe-admin"));
    crate::sincronia::sincronizar(&a.estado).await.unwrap();
    assert_eq!(chefe.pedir("GET", &doc, None).await.0, 404);
    assert_eq!(
        chefe
            .pedir("GET", &format!("/canais/{canal}/informacoes"), None)
            .await
            .0,
        404
    );
    assert!(
        !chefe
            .get("/canais")
            .await
            .to_string()
            .contains("\"espaco\":\"ia\"")
    );
    let marca: bool =
        sqlx::query_scalar("SELECT administrador(id) FROM usuarios WHERE login = 'chefe'")
            .fetch_one(&a.raiz)
            .await
            .unwrap();
    assert!(!marca);
}

/// Conta local comum gravada direto no banco (a API de contas vem depois).
async fn conta_comum(a: &Ambiente, login: &str) -> i64 {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO usuarios (login, nome, tipo) VALUES ($1, $1, 'local') RETURNING id",
    )
    .bind(login)
    .fetch_one(&a.raiz)
    .await
    .unwrap();
    sqlx::query("INSERT INTO senhas_contas (usuario_id, hash) VALUES ($1, $2)")
        .bind(id)
        .bind(crate::sessao::hash_senha(SENHA_LOCAL).unwrap())
        .execute(&a.raiz)
        .await
        .unwrap();
    id
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn segunda_conta_local_nao_ve_nada_restrito() {
    let a = ambiente().await;
    let local = Cliente::local(&a).await;
    assert_eq!(local.confirmar(SENHA_LOCAL).await, 204);
    let restrito = json!({ "categoria_id": 1, "nome": "so-rede", "grupo_leitura": "rede" });
    let canal = criar(&local, "/canais", restrito).await;
    let corpo = json!({ "tipo": "doc", "canal_id": canal, "titulo": "Isca da rede",
        "conteudo": "Senha: ||Valor-isca-2026||", "grupo_segredo": "rede" });
    assert_eq!(local.status("POST", "/documentos", corpo).await, 201);
    let ia = json!({ "nome": "Isca IA", "espaco": "ia", "grupo_leitura": null });
    criar(&local, "/categorias", ia).await;

    conta_comum(&a, "comum").await;
    let comum = Cliente::entrar(&a, "/sessao/local", "comum", SENHA_LOCAL)
        .await
        .unwrap();
    let eu = comum.get("/sessao").await;
    assert_eq!(eu["admin"], false, "{eu}");
    for rota in [
        "/canais",
        "/documentos",
        "/documentos?q=isca",
        "/feed",
        "/segredos",
        "/usuarios",
    ] {
        let v = comum.get(rota).await.to_string().to_lowercase();
        assert!(!v.contains("isca") && !v.contains("so-rede"), "{rota}: {v}");
    }
    assert_eq!(
        comum
            .status("GET", &format!("/canais/{canal}/informacoes"), Value::Null)
            .await,
        404
    );
    let (status, ..) = comum.pedir("GET", "/auditoria", None).await;
    assert_eq!(status, 403);
    // A emergência continua vendo tudo.
    assert!(local.get("/canais").await.to_string().contains("so-rede"));
}

#[path = "testes_permissoes.rs"]
mod permissoes;

#[path = "testes_registros.rs"]
mod registros;

#[path = "testes_importacoes.rs"]
mod importacoes;

#[path = "testes_telas.rs"]
mod telas;

#[path = "testes_identidade.rs"]
mod identidade;

#[path = "../tests/comum/png.rs"]
mod png_sintetico;

/// Exercita a visibilidade e a limpeza pela API em um banco descartável.
#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn anexo_publicado_sobrevive_limpeza_e_exclusao_preserva_historico() {
    use std::io::Cursor;
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    let beto = Cliente::ad(&a, "beto").await;
    let local = Cliente::local(&a).await;

    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 3)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let enviar = |bytes: Vec<u8>| {
        ana.app.clone().oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/anexos")
                .header(header::COOKIE, ana.cookie.as_ref().unwrap())
                .header("x-csrf", ana.csrf.as_ref().unwrap())
                .body(Body::from(bytes))
                .unwrap(),
        )
    };
    let mut grande = Cursor::new(Vec::new());
    image::DynamicImage::new_luma8(4100, 10000)
        .write_to(&mut grande, image::ImageFormat::Png)
        .unwrap();
    for entrada in [
        b"<html>".as_slice(),
        b"<svg/>",
        b"PK\x03\x04",
        b"\x89PNG\r\n\x1a\n",
        grande.get_ref(),
        &png_sintetico::png(60_000, 60_000, &[], &png_sintetico::zlib_zeros(8 * 33)),
    ] {
        assert_eq!(enviar(entrada.to_vec()).await.unwrap().status(), 422);
        let pedido = Request::builder()
            .uri("/healthz")
            .body(Body::empty())
            .unwrap();
        assert_eq!(a.app.clone().oneshot(pedido).await.unwrap().status(), 200);
    }
    let resposta = enviar(png.get_ref().clone()).await.unwrap();
    assert_eq!(resposta.status(), 201);
    let bytes = axum::body::to_bytes(resposta.into_body(), 1024)
        .await
        .unwrap();
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    let id = v["id"].as_str().unwrap();
    let rota = format!("/anexos/{id}");
    let (status, _, headers) = ana.pedir("GET", &rota, None).await;
    assert_eq!(status, 200);
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(beto.pedir("GET", &rota, None).await.0, 404);

    let resposta = enviar(png.get_ref().clone()).await.unwrap();
    let bytes = axum::body::to_bytes(resposta.into_body(), 1024)
        .await
        .unwrap();
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    let abandonada = v["id"].as_str().unwrap();
    sqlx::query("UPDATE anexos SET criado_em = now() - interval '25 hours'")
        .execute(&a.raiz)
        .await
        .unwrap();
    let autor = sqlx::query_scalar("SELECT autor_id FROM anexos WHERE id = $1")
        .bind(id)
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    let texto = crate::documentos::Texto {
        titulo: "Com imagem".into(),
        conteudo: format!("![Descrição](anexo:{id})"),
        resumo: String::new(),
    };
    let mut tx = a.estado.cfg.pool.begin().await.unwrap();
    crate::fila::entre_mudancas(&mut tx).await.unwrap();
    let documento = crate::documentos::inserir(&mut tx, 1, "doc", autor, &texto)
        .await
        .unwrap();
    crate::anexos::limpar(&a.estado).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        ana.pedir("GET", &format!("/anexos/{abandonada}"), None)
            .await
            .0,
        404
    );
    ana.doc(
        "Rascunho vencido",
        &format!("![Descrição](anexo:{abandonada})"),
    )
    .await;
    assert_eq!(beto.pedir("GET", &rota, None).await.0, 200);
    assert_eq!(
        local
            .status("DELETE", &rota, json!({"motivo":"imagem indevida"}))
            .await,
        428
    );
    assert_eq!(local.confirmar(SENHA_LOCAL).await, 204);
    let grupo = criar(
        &local,
        "/categorias",
        json!({"nome": "Reservado", "grupo_leitura": "rede"}),
    )
    .await;
    let canal = criar(
        &local,
        "/canais",
        json!({"categoria_id": grupo, "nome": "restrito", "grupo_leitura": null}),
    )
    .await;
    sqlx::query("UPDATE documentos SET canal_id = $2 WHERE id = $1")
        .bind(documento)
        .bind(canal)
        .execute(&a.raiz)
        .await
        .unwrap();
    assert_eq!(beto.pedir("GET", &rota, None).await.0, 404);
    beto.doc("Referência sem acesso", &texto.conteudo).await;
    assert_eq!(
        beto.pedir("GET", &rota, None).await,
        beto.pedir("GET", &format!("/anexos/{abandonada}"), None)
            .await
    );
    assert_eq!(ana.pedir("GET", &rota, None).await.0, 200);
    assert_eq!(
        local
            .status("DELETE", &rota, json!({"motivo":"imagem indevida"}))
            .await,
        204
    );
    assert_eq!(ana.pedir("GET", &rota, None).await.0, 410);
    assert_eq!(beto.pedir("GET", &rota, None).await.0, 404);
    let mantendo = json!({"base_numero":1, "titulo":"Imagem apagada",
        "conteudo":texto.conteudo});
    assert_eq!(
        ana.status(
            "POST",
            &format!("/documentos/{documento}/revisoes"),
            mantendo
        )
        .await,
        201
    );

    let apagada: bool = sqlx::query_scalar("SELECT conteudo IS NULL FROM anexos WHERE id = $1")
        .bind(id)
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    assert!(apagada);
    let evento: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM auditoria WHERE acao = 'anexo.apagado' AND objeto = $1",
    )
    .bind(format!("anexo:{id}"))
    .fetch_one(&a.raiz)
    .await
    .unwrap();
    assert_eq!(evento, 1);
    let historico: String =
        sqlx::query_scalar("SELECT conteudo FROM revisoes WHERE documento_id = $1 AND numero = 1")
            .bind(documento)
            .fetch_one(&a.raiz)
            .await
            .unwrap();
    assert_eq!(historico, texto.conteudo);
    a.ad.mudar("ana", |p| p.grupos.retain(|g| g != "rede"));
    crate::sincronia::sincronizar(&a.estado).await.unwrap();
    assert_eq!(ana.pedir("GET", &rota, None).await.0, 404);

    let resposta = enviar(png.into_inner()).await.unwrap();
    let bytes = axum::body::to_bytes(resposta.into_body(), 1024)
        .await
        .unwrap();
    let dados: Value = serde_json::from_slice(&bytes).unwrap();
    let disputado = dados["id"].as_str().unwrap();
    let conteudo = format!("![Descrição](anexo:{disputado})");
    let (primeiro, segundo) = tokio::join!(
        ana.doc("Primeira página", &conteudo),
        ana.doc("Segunda página", &conteudo),
    );
    let dona: i64 = sqlx::query_scalar("SELECT documento_id FROM anexos WHERE id = $1")
        .bind(disputado)
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    assert!([primeiro, segundo].contains(&dona));
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn pacote_com_imagem_mantem_arquivos_ao_reexportar() {
    use std::{fs, io::Cursor};
    let a = ambiente().await;
    let b = ambiente().await;
    let _local_a = Cliente::local(&a).await;
    let _local_b = Cliente::local(&b).await;
    let id = crate::anexos::novo_id().unwrap();
    let com_exif = crate::anexos::novo_id().unwrap();
    let raiz = std::env::temp_dir().join(format!("lastro-pacote-{id}"));
    let entrada = raiz.join("entrada");
    let primeira = raiz.join("primeira");
    let segunda = raiz.join("segunda");
    for pasta in [
        entrada.join("_imagens"),
        entrada.join("notas"),
        primeira.clone(),
        segunda.clone(),
    ] {
        fs::create_dir_all(pasta).unwrap();
    }
    let manifesto = json!({
        "formato": "lastro-pacote/2", "nome": "ilustracoes", "grupo": "Ilustracoes",
        "criado_em": "2026-01-01", "canais": [{"pasta": "notas", "nome": "notas"}]
    });
    fs::write(entrada.join("pacote.json"), manifesto.to_string()).unwrap();
    fs::write(
        entrada.join("notas/um.md"),
        format!("---\ntitulo: Um\ntipo: doc\n---\n![Amostra](../_imagens/{id}.jpg)\n![Foto com EXIF](../_imagens/{com_exif}.jpg)\n"),
    )
    .unwrap();
    use image::ImageEncoder;
    let mut ruido = 936u32;
    let pixels = image::RgbImage::from_fn(2700, 1550, |_, _| {
        image::Rgb(std::array::from_fn(|_| {
            ruido ^= ruido << 13;
            ruido ^= ruido >> 17;
            ruido ^= ruido << 5;
            ruido as u8
        }))
    });
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
        .write_image(pixels.as_raw(), 2700, 1550, image::ExtendedColorType::Rgb8)
        .unwrap();
    let mut png = Cursor::new(Vec::new());
    image::load_from_memory(&jpeg)
        .unwrap()
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    assert!(
        jpeg.len() <= crate::anexos::limite_envio(),
        "JPEG: {} bytes",
        jpeg.len()
    );
    assert!(
        png.get_ref().len() > crate::anexos::limite_envio(),
        "PNG: {} bytes",
        png.get_ref().len()
    );
    fs::write(entrada.join(format!("_imagens/{id}.jpg")), &jpeg).unwrap();
    let mut jpeg_exif = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg_exif, 90);
    encoder
        .set_exif_metadata(
            b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec(),
        )
        .unwrap();
    encoder
        .encode_image(&image::DynamicImage::new_rgb8(3, 2))
        .unwrap();
    fs::write(entrada.join(format!("_imagens/{com_exif}.jpg")), &jpeg_exif).unwrap();
    crate::pacote::importar(&a.estado, &entrada, true, Some("todos"), "humano", false)
        .await
        .unwrap();
    crate::pacote::exportar(&a.estado, "Ilustracoes", &primeira, false)
        .await
        .unwrap();
    crate::pacote::importar(&b.estado, &primeira, true, Some("todos"), "humano", false)
        .await
        .unwrap();
    crate::pacote::exportar(&b.estado, "Ilustracoes", &segunda, false)
        .await
        .unwrap();
    for arquivo in [
        "pacote.json".into(),
        "notas/um.md".into(),
        format!("_imagens/{id}.jpg"),
        format!("_imagens/{com_exif}.jpg"),
    ] {
        assert_eq!(
            fs::read(primeira.join(&arquivo)).unwrap(),
            fs::read(segunda.join(arquivo)).unwrap()
        );
    }
    assert_eq!(
        fs::read(primeira.join(format!("_imagens/{id}.jpg"))).unwrap(),
        jpeg
    );
    let tratado = fs::read(primeira.join(format!("_imagens/{com_exif}.jpg"))).unwrap();
    assert_ne!(tratado, jpeg_exif);
    let mut decoder = image::ImageReader::new(Cursor::new(tratado))
        .with_guessed_format()
        .unwrap()
        .into_decoder()
        .unwrap();
    use image::ImageDecoder;
    assert!(decoder.exif_metadata().unwrap().is_none());
    assert_eq!(decoder.dimensions(), (2, 3));
    fs::write(primeira.join(format!("_imagens/{com_exif}.jpg")), &jpeg).unwrap();
    for aplicar in [false, true] {
        let erro = crate::pacote::importar(
            &b.estado,
            &primeira,
            aplicar,
            Some("todos"),
            "humano",
            false,
        )
        .await
        .unwrap_err();
        assert_eq!(erro.to_string(), "conflito de imagem no pacote");
    }
    // Imagem presa num grupo apagado: para com o motivo, em vez de publicar imagem quebrada.
    sqlx::query("UPDATE categorias SET apagada_em = now() WHERE nome = 'Ilustracoes'")
        .execute(&b.estado.cfg.pool)
        .await
        .unwrap();
    let erro = crate::pacote::importar(&b.estado, &segunda, true, Some("todos"), "humano", false)
        .await
        .unwrap_err();
    assert!(erro.to_string().contains("grupo apagado"), "{erro}");
    fs::remove_dir_all(raiz).unwrap();
}

#[path = "testes_tokens.rs"]
mod tokens;

#[path = "testes_memoria.rs"]
mod memoria;

/// Pacote de um canal; cada nota é (arquivo, linhas extras do cabeçalho).
fn pacote_com_notas(raiz: &std::path::Path, nome: &str, notas: &[(&str, &str)]) {
    std::fs::create_dir_all(raiz.join("notas")).unwrap();
    let manifesto = json!({ "formato": "lastro-pacote/2", "nome": nome, "grupo": "Cofre",
        "criado_em": "2026-01-01", "canais": [{ "pasta": "notas", "nome": "notas" }] });
    std::fs::write(raiz.join("pacote.json"), manifesto.to_string()).unwrap();
    for (arquivo, extra) in notas {
        let nota = format!("---\ntitulo: {arquivo}\ntipo: doc\n{extra}---\ntexto de {arquivo}\n");
        std::fs::write(raiz.join(format!("notas/{arquivo}.md")), nota).unwrap();
    }
}

async fn descricoes(a: &Ambiente) -> Vec<(String, Option<String>)> {
    sqlx::query_as("SELECT titulo, descricao FROM documentos ORDER BY titulo")
        .fetch_all(&a.raiz)
        .await
        .unwrap()
}

/// Revisões, eventos de importação e `atualizadas` do último.
async fn retrato_pacote(a: &Ambiente) -> (i64, i64, Option<String>) {
    sqlx::query_as(
        "SELECT (SELECT count(*) FROM revisoes),
                (SELECT count(*) FROM auditoria WHERE acao = 'pacote.importado'),
                (SELECT detalhes ->> 'atualizadas' FROM auditoria
                 WHERE acao = 'pacote.importado' ORDER BY seq DESC LIMIT 1)",
    )
    .fetch_one(&a.raiz)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn pacote_grava_a_descricao_e_vai_e_volta() {
    use crate::pacote::{exportar, importar};
    let a = ambiente().await;
    let b = ambiente().await;
    let _local_a = Cliente::local(&a).await;
    let _local_b = Cliente::local(&b).await;
    let raiz = std::env::temp_dir().join(format!("lastro-descricao-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&raiz);
    let (entrada, primeira, segunda) = (raiz.join("e"), raiz.join("p"), raiz.join("s"));
    std::fs::create_dir_all(&primeira).unwrap();
    std::fs::create_dir_all(&segunda).unwrap();
    let gravar = async |extra: &str| {
        pacote_com_notas(&entrada, "desc", &[("um", extra), ("dois", "")]);
        importar(&a.estado, &entrada, true, Some("todos"), "humano", false)
            .await
            .unwrap();
    };
    let um = |d: Option<&str>| {
        vec![
            ("dois".to_string(), None),
            ("um".to_string(), d.map(str::to_string)),
        ]
    };
    gravar("descricao: primeira linha\n").await;
    assert_eq!(descricoes(&a).await, um(Some("primeira linha")));
    let antes = retrato_pacote(&a).await;
    gravar("descricao: primeira linha\n").await;
    assert_eq!(retrato_pacote(&a).await, antes);
    gravar("descricao: outra\n").await;
    assert_eq!(descricoes(&a).await, um(Some("outra")));
    assert_eq!(
        retrato_pacote(&a).await,
        (antes.0, antes.1 + 1, Some("1".into()))
    );

    exportar(&a.estado, "Cofre", &primeira, false)
        .await
        .unwrap();
    importar(&b.estado, &primeira, true, Some("todos"), "humano", false)
        .await
        .unwrap();
    exportar(&b.estado, "Cofre", &segunda, false).await.unwrap();
    assert_eq!(descricoes(&b).await, um(Some("outra")));
    for entrada in std::fs::read_dir(primeira.join("notas")).unwrap() {
        let nome = entrada.unwrap().file_name();
        assert_eq!(
            std::fs::read(primeira.join("notas").join(&nome)).unwrap(),
            std::fs::read(segunda.join("notas").join(&nome)).unwrap()
        );
    }

    // Conflito não recebe descrição nova.
    let nota = "---\ntitulo: um\ntipo: doc\ndescricao: nunca\n---\nmudou no pacote\n";
    sqlx::query("UPDATE origens SET hash = 'outro' WHERE caminho = 'notas/um.md'")
        .execute(&a.raiz)
        .await
        .unwrap();
    std::fs::write(entrada.join("notas/um.md"), nota).unwrap();
    importar(&a.estado, &entrada, true, None, "humano", false)
        .await
        .unwrap();
    assert_eq!(descricoes(&a).await, um(Some("outra")));
    std::fs::remove_dir_all(raiz).unwrap();
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn pacote_barra_chave_em_nome_de_pasta_e_de_arquivo() {
    use crate::pacote::importar;
    let a = ambiente().await;
    let _local = Cliente::local(&a).await;
    let raiz = std::env::temp_dir().join(format!("lastro-nomes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&raiz);
    let chave = format!("sk-{}", "a8kd03lmqz7rty2vwx5bnc1phs9gfj4e");
    for pasta in ["notas", chave.as_str()] {
        pacote_com_notas(&raiz, "nomes", &[(chave.as_str(), "")]);
        let manifesto = json!({ "formato": "lastro-pacote/2", "nome": "nomes", "grupo": "Cofre",
            "criado_em": "2026-01-01", "canais": [{ "pasta": pasta, "nome": "notas" }] });
        std::fs::write(raiz.join("pacote.json"), manifesto.to_string()).unwrap();
        let erro = importar(&a.estado, &raiz, true, Some("todos"), "humano", true)
            .await
            .unwrap_err()
            .to_string();
        assert!(erro.contains("chave ou token"), "{erro}");
        assert!(!erro.contains(&chave), "{erro}");
        assert!(descricoes(&a).await.is_empty());
    }
    std::fs::remove_dir_all(raiz).unwrap();
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn pacote_barrado_pela_descricao_e_pular_barradas() {
    use crate::pacote::importar;
    let a = ambiente().await;
    let _local = Cliente::local(&a).await;
    let raiz = std::env::temp_dir().join(format!("lastro-barradas-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&raiz);
    let longa = format!("descricao: {}\n", "a".repeat(161));
    let limite = format!("descricao: {}\n", "a".repeat(160));
    for ruim in [
        longa.as_str(),
        "descricao: Senha: Clara-99\n",
        "descricao: x ||Oculta-99||\n",
    ] {
        pacote_com_notas(&raiz, "barra", &[("boa", &limite), ("ruim", ruim)]);
        let erro = importar(&a.estado, &raiz, true, Some("todos"), "humano", false)
            .await
            .unwrap_err()
            .to_string();
        assert!(erro.contains("barrado"), "{ruim}: {erro}");
        assert!(descricoes(&a).await.is_empty());
    }
    importar(&a.estado, &raiz, true, Some("todos"), "humano", true)
        .await
        .unwrap();
    let gravadas = vec![("boa".to_string(), Some("a".repeat(160)))];
    assert_eq!(descricoes(&a).await, gravadas);
    // A já importada que passa a ser barrada fica como está.
    pacote_com_notas(&raiz, "barra", &[("boa", "descricao: Senha: Clara-99\n")]);
    importar(&a.estado, &raiz, true, None, "humano", true)
        .await
        .unwrap();
    assert_eq!(descricoes(&a).await, gravadas);
    let eventos: i64 =
        sqlx::query_scalar("SELECT count(*) FROM auditoria WHERE acao = 'texto.barrado'")
            .fetch_one(&a.raiz)
            .await
            .unwrap();
    assert_eq!(eventos, 5);
    std::fs::remove_dir_all(raiz).unwrap();
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn pacote_entra_no_espaco_ia_sem_misturar() {
    use crate::pacote::importar;
    let a = ambiente().await;
    let _local = Cliente::local(&a).await;
    let raiz = std::env::temp_dir().join(format!("lastro-ia-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&raiz);
    pacote_com_notas(&raiz.join("h"), "de-gente", &[("um", "")]);
    pacote_com_notas(&raiz.join("i"), "da-ia", &[("dois", "descricao: d\n")]);
    let (h, i) = (raiz.join("h"), raiz.join("i"));
    importar(&a.estado, &h, true, Some("todos"), "humano", false)
        .await
        .unwrap();
    assert!(
        importar(&a.estado, &i, true, Some("todos"), "ia", false)
            .await
            .is_err()
    );
    for _ in 0..2 {
        importar(&a.estado, &i, true, None, "ia", false)
            .await
            .unwrap();
    }
    let grupos: Vec<(String, Option<String>, i64)> = sqlx::query_as(
        "SELECT g.espaco, quem_ve(g.id, NULL), count(d.id) FROM categorias g
         JOIN canais c ON c.categoria_id = g.id JOIN documentos d ON d.canal_id = c.id
         WHERE g.nome = 'Cofre' GROUP BY g.id, g.espaco ORDER BY g.espaco",
    )
    .fetch_all(&a.raiz)
    .await
    .unwrap();
    assert_eq!(grupos, [("humano".into(), None, 1), ("ia".into(), None, 1)]);
    for (pasta, quem, espaco) in [(&i, Some("todos"), "humano"), (&h, None, "ia")] {
        let erro = importar(&a.estado, pasta, true, quem, espaco, false)
            .await
            .unwrap_err()
            .to_string();
        assert!(erro.contains("outro espaço"), "{erro}");
    }
    std::fs::remove_dir_all(raiz).unwrap();
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn livro_grava_tudo_ou_nada() {
    use crate::pacote::{Entrada, Lote, Opcoes, Pasta, Resultado, gravar};
    let a = ambiente().await;
    let _local = Cliente::local(&a).await;
    let autor = crate::sessao::autor_local(&a.estado).await.unwrap();
    let eu = crate::sessao::Autenticado {
        token: String::new(),
        sessao: crate::sessao::sessao_local(autor),
    };
    let lote = |nome: &str, notas: &[(&str, &str, &str)]| Lote {
        nome: nome.into(),
        grupo: "Estante".into(),
        canais: vec![Pasta {
            pasta: "livro".into(),
            nome: "Livro".into(),
        }],
        entradas: notas
            .iter()
            .map(|(caminho, descricao, texto)| Entrada {
                caminho: (*caminho).into(),
                canal: 0,
                cabecalho: lastro_core::pacote::Cabecalho {
                    titulo: format!("{caminho} · Livro"),
                    tipo: "doc".into(),
                    revisar_em: None,
                    descricao: Some((*descricao).into()),
                },
                texto: (*texto).into(),
            })
            .collect(),
        barradas: Vec::new(),
        imagens: None,
        livro: None,
    };
    let aplicar = async |l: Lote| -> Resultado {
        let opcoes = Opcoes {
            aplicar: true,
            quem_ve: None,
            espaco: "ia",
            pular_barradas: true,
            tudo_ou_nada: true,
            pai: None,
        };
        gravar(&a.estado, &eu, l, &opcoes, |_| {}).await.unwrap()
    };
    let um: &[_] = &[("um", "d", "texto")];
    let r = aplicar(lote("livro-a", um)).await;
    assert!(r.gravado && r.novas == ["um"]);
    let r = aplicar(lote("livro-a", um)).await;
    assert!(r.gravado && r.iguais == 1);
    let contar = async || -> (i64, i64) {
        sqlx::query_as("SELECT (SELECT count(*) FROM documentos), (SELECT count(*) FROM revisoes)")
            .fetch_one(&a.raiz)
            .await
            .unwrap()
    };
    let antes = contar().await;

    // Descrição vinda do arquivo muda: entra.
    let r = aplicar(lote("livro-a", &[("um", "outra", "texto")])).await;
    assert!(r.gravado && r.atualizadas == ["um"]);

    // Descrição editada no Lastro: conflito, e a página nova não entra.
    sqlx::query("UPDATE documentos SET descricao = 'minha'")
        .execute(&a.raiz)
        .await
        .unwrap();
    let dois = [("um", "outra", "texto"), ("dois", "d", "mais")];
    let r = aplicar(lote("livro-a", &dois)).await;
    assert!(!r.gravado);
    assert_eq!(r.conflitos[0].motivo, "descrição editada no Lastro");

    // Linha com cara de senha: nada entra, mesmo pedindo para pular.
    let ruim = [("tres", "d", "ok"), ("quatro", "d", "a\nSenha: Clara-99")];
    let r = aplicar(lote("livro-b", &ruim)).await;
    assert!(!r.gravado);
    assert_eq!(r.barradas[0].linha, Some(2));

    // O mesmo livro mandado para outro canal não se divide.
    let mut outro = lote("livro-a", &[("um", "outra", "texto"), ("seis", "d", "x")]);
    outro.canais[0].nome = "Outro canal".into();
    let r = aplicar(outro).await;
    assert!(!r.gravado);
    assert_eq!(r.conflitos[0].motivo, "já importada em outro canal");
    // Nem só com capítulos novos.
    let mut outro = lote("livro-a", &[("sete", "d", "x")]);
    outro.canais[0].nome = "Outro canal".into();
    assert!(!aplicar(outro).await.gravado);

    // Canal que o lote não tem vira barrada, sem pânico.
    let mut torto = lote("livro-d", &[("oito", "d", "x")]);
    torto.entradas[0].canal = 1;
    let r = aplicar(torto).await;
    assert!(!r.gravado);
    assert_eq!(r.barradas[0].motivo, "canal inexistente no lote");

    // Outro livro com o mesmo nome não entra no canal deste.
    let r = aplicar(lote("livro-c", &[("cinco", "d", "x")])).await;
    assert!(!r.gravado && r.conflitos.len() == 1);
    assert_eq!(contar().await, antes);
}
