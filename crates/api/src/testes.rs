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
    ldap::{Diretorio, ErroAd, Futuro, Pessoa},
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
        };
        contas.push((pessoa, format!("senha-{login}")));
    }

    fn mudar(&self, login: &str, f: impl FnOnce(&mut Pessoa)) {
        let mut contas = self.contas.lock().unwrap();
        f(&mut contas.iter_mut().find(|c| c.0.login == login).unwrap().0);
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

    fn conferir<'a>(
        &'a self,
        guids: &'a [String],
    ) -> Futuro<'a, Result<Vec<Option<Pessoa>>, ErroAd>> {
        Box::pin(async move {
            self.no_ar()?;
            let contas = self.contas.lock().unwrap();
            Ok(guids
                .iter()
                .map(|g| contas.iter().find(|c| &c.0.guid == g).map(|c| c.0.clone()))
                .collect())
        })
    }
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

    let estado = Arc::new(Estado::novo(Config {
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
    }));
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
        let corpo = json!({ "tipo": "doc", "titulo": titulo, "conteudo": conteudo });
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
    let doc = json!({ "tipo": "doc", "titulo": "t", "conteudo": "c" });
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

    let h = json!({ "tipo": "doc", "espaco": "hermes", "titulo": "h", "conteudo": "c" });
    let (_, v, _) = ana.pedir("POST", "/documentos", Some(h)).await;
    assert_eq!(
        ana.get(&format!("/documentos/{}", v["id"])).await["estado_revisao"],
        "nao_revisado"
    );
    assert_eq!(
        ana.status(
            "POST",
            "/documentos",
            json!({ "tipo": "outro", "titulo": "t", "conteudo": "c" })
        )
        .await,
        422
    );
    assert_eq!(
        ana.status(
            "POST",
            "/documentos",
            json!({ "tipo": "doc", "titulo": "  ", "conteudo": "c" })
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
            let mut novo = json!({ "tipo": "doc", "titulo": "t", "conteudo": "c", "resumo": "r" });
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
    assert_eq!(lista["itens"].as_array().unwrap().len(), 2);

    // Fora do grupo, nem confirmando a senha; administrador também não.
    assert_eq!(beto.confirmar("senha-beto").await, 204);
    assert_eq!(beto.revelar(&id).await.0, 403);
    assert_eq!(chefe.confirmar("senha-chefe").await, 204);
    assert_eq!(chefe.revelar(&id).await.0, 403);
    assert_eq!(
        beto.status(
            "PUT",
            &format!("/segredos/{id}/valor"),
            json!({ "valor": "Outro-Valor-2" })
        )
        .await,
        403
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
                json!({ "tipo": "doc", "titulo": "t", "conteudo": v })
            )
            .await,
            422
        );
    }

    // A conta local revela com o AD fora do ar.
    a.ad.fora.store(true, Ordering::SeqCst);
    let local = Cliente::local(&a).await;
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
    sqlx::query("INSERT INTO segredos (id, rotulo, tipo, caminho_cofre, grupo_leitura, criado_por, alterado_por)
                 SELECT 'aaaaaaaa', 'r', 't', 'aaaaaaaa', 'rede', id, id FROM usuarios WHERE login = 'ana'")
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
        json!({ "nome": "Pessoa ana", "login": "ana", "ativo": false })
    );
    let feed = chefe.get("/feed").await;
    let da_ana = feed["itens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["autor"]["login"] == "ana")
        .unwrap();
    assert_eq!(da_ana["autor"]["ativo"], false);

    let usuarios = chefe.get("/usuarios").await;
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
    let v = chefe.get("/auditoria?acao=sessao.entrou").await;
    assert_eq!(v["itens"].as_array().unwrap().len(), 2);
    let v = chefe
        .get(&format!("/auditoria?antes={}", v["itens"][0]["seq"]))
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

    let criar = |texto: &str| json!({ "tipo": "doc", "titulo": "t", "conteudo": texto });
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
                    json!({ "tipo": "doc", "titulo": "t", "conteudo": "Ab:12=xy" }),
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
