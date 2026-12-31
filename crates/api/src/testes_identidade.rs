//! docs/identidade.md, entrega 1.

use super::*;

const HOST: &str = "lastro.localhost";

/// Pedido sem sessão, como o navegador faz na primeira página. Devolve também o cliente logado.
async fn publico(
    a: &Ambiente,
    rota: &str,
    origem: Option<&str>,
    corpo: Value,
) -> (StatusCode, Value, Option<String>, Option<Cliente>) {
    let mut p = Request::post(format!("/api{rota}"))
        .header(header::HOST, HOST)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(o) = origem {
        p = p.header(header::ORIGIN, o);
    }
    let r = a
        .app
        .clone()
        .oneshot(p.body(Body::from(corpo.to_string())).unwrap())
        .await
        .unwrap();
    let status = r.status();
    let cookie = r
        .headers()
        .get(header::SET_COOKIE)
        .map(|c| c.to_str().unwrap().to_string());
    let bytes = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let cliente = cookie.as_ref().map(|c| Cliente {
        app: a.app.clone(),
        cookie: Some(c.split(';').next().unwrap().to_string()),
        csrf: v["csrf"].as_str().map(str::to_string),
    });
    (status, v, cookie, cliente)
}

fn nova(login: &str) -> Value {
    json!({ "nome": "Dona da Casa", "login": login, "senha": "uma-senha-comprida-77" })
}

async fn instalacao_nova(ajustar: impl FnOnce(&mut Config)) -> Ambiente {
    ambiente_sob(None, |c| {
        c.diretorio = None;
        c.local = None;
        c.modo = Modo::Local;
        ajustar(c);
    })
    .await
}

fn sem_tls(c: &mut Config, modo: Modo) {
    c.modo = modo;
    c.endereco = Endereco::ler("127.0.0.1", HOST, "nao", modo).unwrap();
}

async fn config(a: &Ambiente) -> Value {
    let anonimo = Cliente {
        app: a.app.clone(),
        cookie: None,
        csrf: None,
    };
    anonimo.get("/config").await
}

#[tokio::test]
#[ignore]
async fn primeiro_acesso_cria_um_administrador_e_some() {
    let a = instalacao_nova(|_| {}).await;
    assert_eq!(config(&a).await["primeiro_acesso"], true);
    assert_eq!(config(&a).await["codigo"], false);
    let chave = format!("sk-{}", "a8Kd03LmQz7RtY2vWx5BnC1pHs9GfJ4e");
    for campo in ["login", "nome"] {
        let mut ruim = nova("dona");
        ruim[campo] = json!(chave);
        let (status, v, ..) = publico(&a, "/primeiro-acesso", None, ruim).await;
        assert_eq!(
            (status.as_u16(), &v["campo"], &v["motivo"]),
            (422, &json!(campo), &json!("chave"))
        );
        assert!(!v.to_string().contains(&chave));
    }
    let (um, dois) = tokio::join!(
        publico(&a, "/primeiro-acesso", None, nova("dona")),
        publico(&a, "/primeiro-acesso", None, nova("intruso")),
    );
    let mut status = [um.0, dois.0];
    status.sort();
    assert_eq!(status, [StatusCode::OK, StatusCode::NOT_FOUND]);
    let (_, eu, cookie, cliente) = if um.0 == StatusCode::OK { um } else { dois };
    assert_eq!((&eu["admin"], &eu["role"]), (&json!(true), &json!("admin")));
    assert_eq!(eu["source"], "local");
    assert!(cookie.unwrap().starts_with("__Host-sessao="));
    // Já entrou, e a primeira página se escreve sem mais nada.
    let c = cliente.unwrap();
    let doc = json!({ "tipo": "doc", "canal_id": 1, "titulo": "primeira", "conteudo": "oi" });
    assert_eq!(c.status("POST", "/documentos", doc).await, 201);
    let gerencia: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM acessos ac JOIN usuarios u ON u.id = ac.usuario_id WHERE ac.nivel = 3)",
    )
    .fetch_one(&a.raiz)
    .await
    .unwrap();
    assert!(gerencia, "ninguém gerencia o grupo que veio na instalação");

    assert_eq!(config(&a).await["primeiro_acesso"], false);
    sqlx::query("UPDATE usuarios SET ativo = false, desativado_em = now()")
        .execute(&a.raiz)
        .await
        .unwrap();
    let (status, ..) = publico(&a, "/primeiro-acesso", None, nova("outra")).await;
    assert_eq!(status, 404);
}

#[tokio::test]
#[ignore]
async fn primeiro_acesso_nao_existe_com_conta_ja_configurada() {
    for ajustar in [(|c: &mut Config| c.local = None) as fn(&mut Config), |c| {
        c.diretorio = None;
        c.modo = Modo::Local;
    }] {
        let a = ambiente_sob(None, ajustar).await;
        let (status, ..) = publico(&a, "/primeiro-acesso", None, nova("dona")).await;
        assert_eq!(status, 404);
    }
}

#[tokio::test]
#[ignore]
async fn fora_de_loopback_o_primeiro_acesso_pede_o_codigo() {
    let a = instalacao_nova(|c| c.codigo = Some("abc123".into())).await;
    assert_eq!(config(&a).await["codigo"], true);
    let (status, v, ..) = publico(&a, "/primeiro-acesso", None, nova("dona")).await;
    assert_eq!((status.as_u16(), &v["campo"]), (422, &json!("codigo")));
    let mut certa = nova("dona");
    certa["codigo"] = "abc123".into();
    let mut curta = certa.clone();
    curta["senha"] = "curta".into();
    assert_eq!(publico(&a, "/primeiro-acesso", None, curta).await.0, 422);
    let origem = Some("https://mal.exemplo");
    assert_eq!(
        publico(&a, "/primeiro-acesso", origem, certa.clone())
            .await
            .0,
        403
    );
    assert_eq!(publico(&a, "/primeiro-acesso", None, certa).await.0, 200);
}

#[tokio::test]
#[ignore]
async fn none_abre_sem_senha_mas_nao_confirma() {
    let fechado = ambiente().await;
    let (status, ..) = publico(&fechado, "/sessao/aberta", None, json!({})).await;
    assert_eq!(status, 404);

    let a = instalacao_nova(|c| sem_tls(c, Modo::Aberto)).await;
    assert_eq!(config(&a).await["aberto"], true);
    // Sem conta nenhuma, não há o que abrir: vale o primeiro acesso.
    assert_eq!(publico(&a, "/sessao/aberta", None, json!({})).await.0, 401);
    let (status, _, cookie, _) = publico(&a, "/primeiro-acesso", None, nova("dona")).await;
    assert_eq!(status, 200);
    let cookie = cookie.unwrap();
    assert!(
        cookie.starts_with("sessao=") && !cookie.contains("Secure"),
        "{cookie}"
    );
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));

    for origem in [
        "http://localhost:3000",
        "https://mal.exemplo",
        "https://lastro.localhost",
    ] {
        let (status, ..) = publico(&a, "/sessao/aberta", Some(origem), json!({})).await;
        assert_eq!(status, 403, "{origem}");
    }
    let origem = Some("http://lastro.localhost");
    let (status, eu, _, cliente) = publico(&a, "/sessao/aberta", origem, json!({})).await;
    assert_eq!((status.as_u16(), &eu["source"]), (200, &json!("aberto")));
    assert_eq!(eu["login"], "dona");
    let c = cliente.unwrap();
    assert_eq!(c.get("/sessao").await["login"], "dona");
    // Mudar permissão continua pedindo a senha da conta.
    let conta = json!({ "login": "colega", "nome": "Colega" });
    assert_eq!(c.status("POST", "/contas", conta.clone()).await, 428);
    assert_eq!(c.confirmar("errada-errada-1").await, 401);
    assert_eq!(c.confirmar("uma-senha-comprida-77").await, 204);
    assert_eq!(c.status("POST", "/contas", conta).await, 201);
}

#[tokio::test]
#[ignore]
async fn none_so_com_a_conta_de_emergencia_abre_ela() {
    let a = ambiente_sob(None, |c| {
        c.diretorio = None;
        sem_tls(c, Modo::Aberto);
    })
    .await;
    let (status, eu, ..) = publico(&a, "/sessao/aberta", None, json!({})).await;
    assert_eq!((status.as_u16(), &eu["emergencia"]), (200, &json!(true)));
}

#[tokio::test]
#[ignore]
async fn com_ldap_das_contas_locais_so_entra_a_emergencia() {
    let a = ambiente_sob(None, |c| c.modo = Modo::Ldap).await;
    let e = Cliente::local(&a).await;
    assert_eq!(e.confirmar(SENHA_LOCAL).await, 204);
    let (status, v, _) = e
        .pedir(
            "POST",
            "/contas",
            Some(json!({ "login": "comum", "nome": "Comum" })),
        )
        .await;
    assert_eq!(status, 201, "{v}");
    let senha = v["senha_inicial"].as_str().unwrap();
    let entrada = Cliente::entrar(&a, "/sessao/local", "comum", senha).await;
    assert_eq!(entrada.err(), Some(StatusCode::UNAUTHORIZED));
    assert_eq!(
        Cliente::ad(&a, "ana").await.get("/sessao").await["source"],
        "ldap"
    );
}

#[test]
fn modulos_de_conteudo_nao_conhecem_ad_nem_tipo_de_conta() {
    for (nome, fonte) in [
        ("acesso", include_str!("acesso.rs")),
        ("canais", include_str!("canais.rs")),
        ("consultas", include_str!("consultas.rs")),
        ("documentos", include_str!("documentos.rs")),
        ("fila", include_str!("fila.rs")),
        ("pacote", include_str!("pacote.rs")),
        ("registros", include_str!("registros.rs")),
        ("segredos", include_str!("segredos.rs")),
    ] {
        let codigo = fonte
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .filter(|l| !(nome == "fila" && l.contains("u.tipo = 'local'")))
            .collect::<Vec<_>>()
            .join("\n")
            .to_lowercase();
        for proibido in [
            "ldap",
            "diretorio",
            "guid",
            "grupos_ad",
            "'pessoa'",
            "'local'",
            "u.tipo",
        ] {
            assert!(!codigo.contains(proibido), "{nome}.rs cita {proibido}");
        }
    }
}

#[test]
fn modo_e_endereco() {
    assert_eq!(Modo::ler("", false).unwrap().0, Modo::Local);
    let (modo, aviso) = Modo::ler("", true).unwrap();
    assert!(modo == Modo::Both && aviso.is_some());
    assert_eq!(Modo::ler("none", false).unwrap().0, Modo::Aberto);
    assert!(Modo::ler("Local", false).is_err() && Modo::ler("aberto", false).is_err());

    for (bind, host) in [("127.0.0.1", "localhost"), ("::1", "lastro.localhost")] {
        assert!(Endereco::ler(bind, host, "nao", Modo::Aberto).is_ok());
    }
    for (bind, host) in [
        ("0.0.0.0", "localhost"),
        ("192.168.0.10", "localhost"),
        ("100.64.0.3", "localhost"),
        ("", "localhost"),
        ("127.0.0.1", "lastro.exemplo.lan"),
        ("127.0.0.1", "localhost.exemplo.com"),
        ("127.0.0.1", "meulocalhost"),
    ] {
        assert!(
            Endereco::ler(bind, host, "", Modo::Aberto).is_err(),
            "{bind} {host}"
        );
        assert!(
            Endereco::ler(bind, host, "nao", Modo::Local).is_err(),
            "{bind} {host}"
        );
        assert!(Endereco::ler(bind, host, "", Modo::Local).unwrap().tls);
    }
    assert!(Endereco::ler("127.0.0.1", "localhost", "false", Modo::Local).is_err());
}

#[test]
fn mesma_origem() {
    let e = Endereco::ler("127.0.0.1", "localhost", "nao", Modo::Aberto).unwrap();
    let pedido = |host: &str, origem: Option<&str>| {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, host.parse().unwrap());
        if let Some(o) = origem {
            h.insert(header::ORIGIN, o.parse().unwrap());
        }
        e.exigir_mesma_origem(&h).is_ok()
    };
    assert!(pedido("localhost", None));
    assert!(pedido("localhost:8080", Some("http://localhost:8080")));
    assert!(!pedido("localhost", Some("http://localhost:3000")));
    assert!(!pedido("localhost", Some("http://mal.exemplo")));
    assert!(!pedido("localhost", Some("null")));
    assert!(!pedido("mal.exemplo", None));
}

#[tokio::test]
#[ignore]
async fn administrador_guarda_segredo_numa_equipe_que_acabou_de_nomear() {
    let a = instalacao_nova(|_| {}).await;
    let (status, _, _, cliente) = publico(&a, "/primeiro-acesso", None, nova("dona")).await;
    assert_eq!(status, 200);
    let c = cliente.unwrap();
    let segredo = json!({ "rotulo": "r", "tipo": "senha", "grupo_leitura": "Casa", "valor": "Valor-casa-4471" });
    let (status, v, _) = c.pedir("POST", "/segredos", Some(segredo)).await;
    assert_eq!(status, 201, "{v}");
    let doc = json!({ "tipo": "doc", "canal_id": 1, "titulo": "t",
        "conteudo": "Senha: ||Valor-doc-4472||", "grupo_segredo": "Sítio" });
    let (status, v, _) = c.pedir("POST", "/documentos", Some(doc)).await;
    assert_eq!(status, 201, "{v}");
    // Quem cria é membro e responsável; sem AD, não nasce vínculo de rede.
    let contagem: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM equipe_membros), (SELECT count(*) FROM equipe_responsaveis),
                (SELECT count(*) FROM equipe_ad)",
    )
    .fetch_one(&a.raiz)
    .await
    .unwrap();
    assert_eq!(contagem, (2, 2, 0));
}

#[tokio::test]
#[ignore]
async fn pessoa_do_ad_e_conta_local_na_mesma_equipe_recebem_o_mesmo() {
    let a = ambiente().await;
    let e = Cliente::local(&a).await;
    assert_eq!(e.confirmar(SENHA_LOCAL).await, 204);

    let criar = async |rota: &str, corpo: Value| {
        let (status, v, _) = e.pedir("POST", rota, Some(corpo)).await;
        assert!(status.is_success(), "{rota}: {status} {v}");
        v
    };
    // Um grupo restrito à equipe `rede`, com página e senha: há o que ver e o que esconder.
    let grupo = json!({ "nome": "Infra", "grupo_leitura": "rede" });
    let g = criar("/categorias", grupo).await["id"].clone();
    let canal = json!({ "categoria_id": g, "nome": "switches", "grupo_leitura": null });
    let c = criar("/canais", canal).await["id"].clone();
    let doc = json!({ "tipo": "doc", "canal_id": c, "titulo": "Core", "conteudo": "porta 24" });
    let doc = criar("/documentos", doc).await["id"].clone();
    e.segredo("rede", "Valor-da-rede-9931").await;

    let v = criar("/contas", json!({ "login": "igual", "nome": "Igual" })).await;
    let id: i64 =
        sqlx::query_scalar("UPDATE senhas_contas SET vence_em = NULL RETURNING usuario_id")
            .fetch_one(&a.raiz)
            .await
            .unwrap();
    // `ana` está nos grupos `equipe` e `rede`; a conta local entra nas equipes de mesmo nome.
    sqlx::query(
        "INSERT INTO equipe_membros (equipe_id, usuario_id)
         SELECT id, $1 FROM equipes WHERE nome IN ('equipe', 'rede')",
    )
    .bind(id)
    .execute(&a.raiz)
    .await
    .unwrap();

    let senha = v["senha_inicial"].as_str().unwrap();
    let local = Cliente::entrar(&a, "/sessao/local", "igual", senha)
        .await
        .unwrap();
    let ad = Cliente::ad(&a, "ana").await;
    let sem = Cliente::ad(&a, "beto").await;
    for rota in [
        "/canais".to_string(),
        "/documentos".to_string(),
        format!("/documentos/{doc}"),
        "/segredos".to_string(),
        "/feed".to_string(),
    ] {
        let (um, dois) = (
            ad.pedir("GET", &rota, None).await,
            local.pedir("GET", &rota, None).await,
        );
        assert_eq!((um.0, &um.1), (dois.0, &dois.1), "{rota}");
        assert_eq!(um.0, 200, "{rota}");
    }
    let (um, dois) = (ad.get("/sessao").await, local.get("/sessao").await);
    for campo in ["role", "admin", "poderes"] {
        assert_eq!(um[campo], dois[campo], "{campo}");
    }
    let rota = format!("/documentos/{doc}");
    assert_eq!(sem.pedir("GET", &rota, None).await.0, 404);
}

#[tokio::test]
#[ignore]
async fn sem_ad_as_rotas_de_ad_nao_o_citam() {
    let a = instalacao_nova(|_| {}).await;
    let (_, _, _, cliente) = publico(&a, "/primeiro-acesso", None, nova("dona")).await;
    let c = cliente.unwrap();
    assert_eq!(c.pedir("GET", "/ad/grupos/rede", None).await.0, 404);
    assert_eq!(config(&a).await["ad"], false);
}
