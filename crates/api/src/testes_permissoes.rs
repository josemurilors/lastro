//! Aceite de docs/permissoes.md pela API (itens 1 a 6, 8, 10 e 12; o 7 é do testes/banco.sh).

use super::*;

const SENHA: &str = "uma senha bem comprida 1";

/// Grava e, se a API devolver a prévia, confirma o que ela mostrou.
async fn aplicar(quem: &Cliente, metodo: &str, rota: &str, mut corpo: Value) -> (u16, Value) {
    let (status, v, _) = quem.pedir(metodo, rota, Some(corpo.clone())).await;
    if status != 409 || v["previa"].is_null() {
        return (status.as_u16(), v);
    }
    corpo["previa"] = v["previa"]["previa"].clone();
    let (status, v, _) = quem.pedir(metodo, rota, Some(corpo)).await;
    (status.as_u16(), v)
}

async fn gravar(quem: &Cliente, metodo: &str, rota: &str, corpo: Value) -> Value {
    let (status, v) = aplicar(quem, metodo, rota, corpo).await;
    assert!(
        (200..300).contains(&status),
        "{metodo} {rota}: {status} {v}"
    );
    v
}

async fn emergencia(a: &Ambiente) -> Cliente {
    let c = Cliente::local(a).await;
    assert_eq!(c.confirmar(SENHA_LOCAL).await, 204);
    c
}

/// Conta criada pela tela, já com a senha trocada e confirmada. Devolve (id, cliente).
async fn conta(a: &Ambiente, quem: &Cliente, login: &str) -> (i64, Cliente) {
    let v = gravar(
        quem,
        "POST",
        "/contas",
        json!({ "login": login, "nome": login }),
    )
    .await;
    let inicial = v["senha_inicial"].as_str().unwrap().to_string();
    let c = Cliente::entrar(a, "/sessao/local", login, &inicial)
        .await
        .unwrap();
    assert_eq!(
        c.pedir("GET", "/canais", None).await.0,
        403,
        "senha inicial"
    );
    let troca = json!({ "atual": inicial, "nova": SENHA });
    assert_eq!(c.status("POST", "/sessao/senha", troca).await, 204);
    let c = Cliente::entrar(a, "/sessao/local", login, SENHA)
        .await
        .unwrap();
    assert_eq!(c.confirmar(SENHA).await, 204);
    (v["id"].as_i64().unwrap(), c)
}

async fn equipe(quem: &Cliente, nome: &str, membros: &[i64], responsaveis: &[i64]) -> i64 {
    let v = gravar(quem, "POST", "/equipes", json!({ "nome": nome })).await;
    let id = v["id"].as_i64().unwrap();
    let corpo = json!({ "membros": membros, "responsaveis": responsaveis });
    gravar(quem, "PUT", &format!("/equipes/{id}"), corpo).await;
    id
}

async fn papel(
    quem: &Cliente,
    nome: &str,
    poderes: &[&str],
    usuarios: &[i64],
    equipes: &[i64],
) -> i64 {
    let corpo = json!({ "nome": nome, "poderes": poderes });
    let v = gravar(quem, "POST", "/papeis", corpo).await;
    let id = v["id"].as_i64().unwrap();
    let corpo =
        json!({ "nome": nome, "poderes": poderes, "usuarios": usuarios, "equipes": equipes });
    gravar(quem, "PUT", &format!("/papeis/{id}"), corpo).await;
    id
}

/// O papel pronto Administrador, com quem o recebe.
async fn administradores(quem: &Cliente, usuarios: &[i64], equipes: &[i64]) -> (u16, Value) {
    let v = quem.get("/papeis").await;
    let p = &v["itens"][0];
    let corpo = json!({ "nome": p["nome"], "poderes": p["poderes"], "usuarios": usuarios, "equipes": equipes });
    aplicar(quem, "PUT", &format!("/papeis/{}", p["id"]), corpo).await
}

async fn poderes(c: &Cliente) -> Value {
    c.get("/sessao").await["poderes"].clone()
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn sem_ad_contas_equipes_e_papel_proprio() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (ana, c_ana) = conta(&a, &e, "maria").await;
    let (bia, c_bia) = conta(&a, &e, "bia").await;
    let (caio, c_caio) = conta(&a, &e, "caio").await;
    let redes = equipe(&e, "Redes", &[bia], &[ana]).await;
    equipe(&e, "Suporte", &[caio], &[caio]).await;
    papel(&e, "Triagem", &["auditoria"], &[], &[redes]).await;
    assert_eq!(poderes(&c_bia).await, json!(["auditoria"]));
    assert_eq!(c_bia.pedir("GET", "/auditoria", None).await.0, 200);
    for fora in [&c_ana, &c_caio] {
        assert_eq!(poderes(fora).await, json!([]));
        assert_eq!(fora.pedir("GET", "/auditoria", None).await.0, 403);
    }
    // O grupo criado só para a equipe aparece para quem é dela.
    let corpo = json!({ "nome": "Cofre de redes", "grupo_leitura": "Redes" });
    let grupo = criar(&e, "/categorias", corpo).await;
    assert!(
        c_bia
            .get("/canais")
            .await
            .to_string()
            .contains("Cofre de redes")
    );
    assert!(
        !c_caio
            .get("/canais")
            .await
            .to_string()
            .contains("Cofre de redes")
    );
    let v = e.get(&format!("/categorias/{grupo}/acessos")).await;
    assert_eq!(v["itens"][0]["nome"], "Redes");
    // Membro que sai perde no pedido seguinte, com a sessão aberta.
    let corpo = json!({ "membros": [], "responsaveis": [ana] });
    gravar(&e, "PUT", &format!("/equipes/{redes}"), corpo).await;
    assert!(
        !c_bia
            .get("/canais")
            .await
            .to_string()
            .contains("Cofre de redes")
    );
    assert_eq!(c_bia.pedir("GET", "/auditoria", None).await.0, 403);
    // Quem mudou fica registrado, com antes e depois.
    let v = e.get("/auditoria?acao=equipe.alterada").await;
    assert_eq!(v["itens"][0]["detalhes"]["antes"]["membros"], json!([bia]));
    assert_eq!(v["itens"][0]["detalhes"]["depois"]["membros"], json!([]));
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn equipe_mista_o_ad_so_tira_quem_ele_pos() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (local, c_local) = conta(&a, &e, "maria").await;
    let beto = Cliente::ad(&a, "beto").await; // grupo equipe
    let ana = Cliente::ad(&a, "ana").await; // grupos equipe e rede
    let mista = equipe(&e, "Mista", &[local], &[local]).await;
    let corpo = json!({ "membros": [local], "responsaveis": [local], "grupos_ad": ["rede"],
        "locais": ["CN=rede,OU=Grupos,DC=exemplo"] });
    gravar(&e, "PUT", &format!("/equipes/{mista}"), corpo).await;
    criar(
        &e,
        "/categorias",
        json!({ "nome": "Da mista", "grupo_leitura": "Mista" }),
    )
    .await;
    let ve = |c: Value| c.to_string().contains("Da mista");
    assert!(ve(ana.get("/canais").await));
    assert!(ve(c_local.get("/canais").await));
    assert!(!ve(beto.get("/canais").await));
    a.ad.mudar("ana", |p| p.grupos.retain(|g| g != "rede"));
    crate::sincronia::sincronizar(&a.estado).await.unwrap();
    assert!(!ve(ana.get("/canais").await));
    assert!(ve(c_local.get("/canais").await));
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn matriz_por_nivel_e_por_poder() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let mut pessoas = Vec::new();
    for login in ["nenhum", "ve", "escreve", "gerencia"] {
        pessoas.push(conta(&a, &e, login).await);
    }
    let grupo = criar(
        &e,
        "/categorias",
        json!({ "nome": "Isca grupo", "grupo_leitura": null }),
    )
    .await;
    let itens: Vec<Value> = (1..4)
        .map(|n| json!({ "usuario": pessoas[n].0, "nivel": n }))
        .collect();
    gravar(
        &e,
        "PUT",
        &format!("/categorias/{grupo}/acessos"),
        json!({ "itens": itens }),
    )
    .await;
    let corpo = json!({ "categoria_id": grupo, "nome": "isca-canal", "grupo_leitura": null });
    let canal = criar(&e, "/canais", corpo).await;
    let corpo = json!({ "tipo": "registro", "canal_id": canal, "titulo": "isca titulo",
        "conteudo": "isca\nSenha: ||Valor-isca-7777||", "resumo": "isca", "grupo_segredo": "equipe" });
    let (status, v, _) = e.pedir("POST", "/documentos", Some(corpo)).await;
    assert_eq!(status, 201, "{v}");
    let (doc, segredo) = (v["id"].as_i64().unwrap(), v["segredos"][0]["id"].clone());
    let segredo = segredo.as_str().unwrap();
    let grupos = e.get("/canais").await;
    let quem = grupos["categorias"]
        .as_array()
        .into_iter()
        .chain(grupos["itens"].as_array())
        .flatten()
        .find(|g| g["id"] == grupo && g["nome"] == "Isca grupo")
        .map(|g| g["grupo_leitura"].clone())
        .unwrap();

    // (nível mínimo, método, caminho, corpo): abaixo dele, recusa sem dizer a isca.
    let casos: Vec<(usize, &str, String, Option<Value>)> = vec![
        (1, "GET", format!("/canais/{canal}/informacoes"), None),
        (1, "GET", format!("/documentos/{doc}"), None),
        (1, "GET", format!("/documentos/{doc}/revisoes"), None),
        (1, "GET", format!("/documentos/{doc}/revisoes/1"), None),
        (1, "GET", format!("/documentos/{doc}/diff?de=1&ate=1"), None),
        (
            2,
            "POST",
            "/documentos".into(),
            Some(json!({ "tipo": "doc", "canal_id": canal, "titulo": "t", "conteudo": "c" })),
        ),
        (
            2,
            "POST",
            format!("/documentos/{doc}/revisoes"),
            Some(json!({ "base_numero": 9, "titulo": "t", "conteudo": "c" })),
        ),
        (
            2,
            "POST",
            format!("/documentos/{doc}/restaurar"),
            Some(json!({ "numero": 1, "base_numero": 9 })),
        ),
        (
            2,
            "PUT",
            format!("/documentos/{doc}/arquivado"),
            Some(json!({ "arquivado": false })),
        ),
        (
            2,
            "PUT",
            format!("/documentos/{doc}/canal"),
            Some(json!({ "canal_id": canal })),
        ),
        (
            3,
            "PUT",
            format!("/categorias/{grupo}"),
            Some(json!({ "nome": "Isca grupo", "grupo_leitura": quem })),
        ),
        (
            3,
            "PUT",
            format!("/canais/{canal}"),
            Some(json!({ "categoria_id": grupo, "nome": "isca-canal", "grupo_leitura": null })),
        ),
        (
            3,
            "POST",
            "/canais".into(),
            Some(json!({ "categoria_id": grupo, "nome": "mais-um", "grupo_leitura": null })),
        ),
        (3, "GET", format!("/categorias/{grupo}/acessos"), None),
        (
            3,
            "PUT",
            format!("/categorias/{grupo}/acessos"),
            Some(json!({ "itens": itens })),
        ),
        (3, "GET", format!("/canais/{canal}/acessos"), None),
        (
            3,
            "PUT",
            format!("/canais/{canal}/acessos"),
            Some(json!({ "propria": false, "itens": [] })),
        ),
    ];
    for (nivel, (_, c)) in pessoas.iter().enumerate() {
        for (minimo, metodo, caminho, corpo) in &casos {
            let (status, v, _) = c.pedir(metodo, caminho, corpo.clone()).await;
            let status = status.as_u16();
            if nivel < *minimo {
                let esperado = if nivel == 0 { 404 } else { 403 };
                assert_eq!(status, esperado, "nível {nivel} {metodo} {caminho}: {v}");
                assert!(nivel > 0 || !v.to_string().contains("isca"), "{v}");
            } else {
                assert!(
                    !matches!(status, 401 | 403 | 404),
                    "nível {nivel} {metodo} {caminho}: {status} {v}"
                );
            }
        }
        for rota in [
            "/canais",
            "/documentos",
            "/documentos?q=isca",
            "/feed",
            "/segredos",
        ] {
            let v = c.get(rota).await.to_string();
            assert!(
                nivel > 0 || !v.contains("isca"),
                "nível {nivel} {rota}: {v}"
            );
        }
        // Escrever não dá revelar.
        assert_eq!(c.revelar(segredo).await.0, 404, "nível {nivel}");
    }

    // Um poder por vez: cada um abre só o que é dele.
    let (outro, _) = conta(&a, &e, "alvo").await;
    for poder in ["pessoas", "canais", "espaco_ia", "auditoria", "agentes"] {
        let (id, c) = conta(&a, &e, &format!("so-{poder}")).await;
        papel(&e, &format!("Só {poder}"), &[poder], &[id], &[]).await;
        for (dono, metodo, rota, corpo) in [
            (
                "pessoas",
                "POST",
                "/contas".to_string(),
                json!({ "login": format!("de-{poder}"), "nome": "n" }),
            ),
            (
                "pessoas",
                "PUT",
                format!("/contas/{outro}/ativa"),
                json!({ "ativa": true }),
            ),
            (
                "pessoas",
                "POST",
                "/equipes".into(),
                json!({ "nome": format!("de {poder}") }),
            ),
            (
                "canais",
                "POST",
                "/categorias".into(),
                json!({ "nome": format!("de {poder}"), "grupo_leitura": null }),
            ),
            (
                "espaco_ia",
                "POST",
                "/categorias".into(),
                json!({ "nome": format!("de {poder}"), "espaco": "ia", "grupo_leitura": null }),
            ),
            ("auditoria", "GET", "/auditoria".into(), Value::Null),
            ("admin", "GET", "/papeis".into(), Value::Null),
            (
                "admin",
                "POST",
                "/papeis".into(),
                json!({ "nome": "x", "poderes": [] }),
            ),
            (
                "admin",
                "PUT",
                "/papeis/1".into(),
                json!({ "nome": "Administrador", "poderes": [] }),
            ),
            ("admin", "POST", format!("/contas/{outro}/senha"), json!({})),
        ] {
            let corpo = (metodo != "GET").then_some(corpo);
            let (status, v, _) = c.pedir(metodo, &rota, corpo).await;
            assert_eq!(
                status.as_u16() != 403,
                dono == poder,
                "{poder} {metodo} {rota}: {status} {v}"
            );
        }
    }
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn ninguem_sobe_o_proprio_acesso() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (eu, c) = conta(&a, &e, "esperto").await;
    let (outro, _) = conta(&a, &e, "outro").await;
    let forte = equipe(&e, "Forte", &[outro], &[eu]).await;
    papel(&e, "Pessoas", &["pessoas"], &[eu], &[]).await;
    let poderoso = papel(&e, "Auditor", &["auditoria"], &[], &[forte]).await;
    let livre = equipe(&e, "Livre", &[], &[eu]).await;
    let membros = json!({ "membros": [eu, outro], "responsaveis": [eu] });
    let vinculo = json!({ "membros": [], "responsaveis": [eu], "grupos_ad": ["rede"] });
    for (metodo, rota, corpo) in [
        ("PUT", format!("/equipes/{forte}"), membros.clone()),
        ("PUT", format!("/equipes/{livre}"), vinculo),
        (
            "PUT",
            format!("/papeis/{poderoso}"),
            json!({ "nome": "Auditor", "poderes": ["canais"], "usuarios": [eu] }),
        ),
        (
            "PUT",
            "/papeis/1".into(),
            json!({ "nome": "Administrador", "poderes": [], "usuarios": [eu] }),
        ),
        (
            "POST",
            "/papeis".into(),
            json!({ "nome": "meu", "poderes": ["canais"] }),
        ),
        ("POST", format!("/contas/{outro}/senha"), json!({})),
        (
            "PUT",
            format!("/contas/{outro}/ativa"),
            json!({ "ativa": false }),
        ),
    ] {
        let (status, v, _) = c.pedir(metodo, &rota, Some(corpo)).await;
        assert_eq!(status, 403, "{metodo} {rota}: {v}");
    }
    let corpo = json!({ "nome": "novo", "grupo_leitura": "equipe-que-nao-existe" });
    assert_ne!(c.status("POST", "/categorias", corpo).await, 201);
    // Conta criada por quem tem `pessoas` nasce sem nada.
    let (_, nova) = conta(&a, &c, "criada").await;
    assert_eq!(poderes(&nova).await, json!([]));

    // Ao mesmo tempo: a equipe ganha um papel e o responsável põe alguém nela. Nunca os dois
    // passam com o responsável decidindo quem recebe o papel.
    for volta in 0..8 {
        let alvo = equipe(&e, &format!("corrida {volta}"), &[], &[eu]).await;
        let corpo =
            json!({ "nome": "Auditor", "poderes": ["auditoria"], "equipes": [forte, alvo] });
        let rota = format!("/papeis/{poderoso}");
        let entra = json!({ "membros": [eu], "responsaveis": [eu] });
        let rota_equipe = format!("/equipes/{alvo}");
        let (_, (status, v)) = tokio::join!(
            aplicar(&e, "PUT", &rota, corpo),
            aplicar(&c, "PUT", &rota_equipe, entra)
        );
        let registro = e.get("/auditoria?limite=200").await;
        let objeto = format!("equipe:{alvo}");
        let papel_antes = registro["itens"].as_array().unwrap().iter().any(|i| {
            i["objeto"] == objeto
                && i["ator"]["login"] == "esperto"
                && i["detalhes"]["antes"]["papeis"] != json!([])
        });
        assert!(
            status == 403 || status == 204 || status == 409,
            "{status} {v}"
        );
        assert!(!papel_antes, "mudou equipe que já tinha papel");
    }
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn o_ultimo_administrador_local_nao_sai() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (um, c_um) = conta(&a, &e, "um").await;
    let (dois, c_dois) = conta(&a, &e, "dois").await;
    assert_eq!(administradores(&e, &[um], &[]).await.0, 204);
    // Último: não perde o papel, não é desativado nem tem a senha refeita. Nem pela emergência.
    assert_eq!(administradores(&c_um, &[], &[]).await.0, 422);
    assert_eq!(administradores(&e, &[], &[]).await.0, 422);
    let desativar = format!("/contas/{um}/ativa");
    assert_eq!(
        e.status("PUT", &desativar, json!({ "ativa": false })).await,
        422
    );
    let senha = format!("/contas/{um}/senha");
    assert_eq!(e.status("POST", &senha, json!({})).await, 422);
    // Com dois, um pedido tira o outro, ao mesmo tempo: sobra um.
    assert_eq!(administradores(&e, &[um, dois], &[]).await.0, 204);
    // O papel é lido antes: dentro da corrida, quem perde já não poderia nem ler.
    let p = e.get("/papeis").await["itens"][0].clone();
    let so = |quem: i64| json!({ "nome": p["nome"], "poderes": p["poderes"], "usuarios": [quem], "equipes": [] });
    let rota = format!("/papeis/{}", p["id"]);
    let (x, y) = tokio::join!(
        aplicar(&c_um, "PUT", &rota, so(um)),
        aplicar(&c_dois, "PUT", &rota, so(dois))
    );
    let ok = [x.0, y.0].iter().filter(|s| **s == 204).count();
    assert_eq!(ok, 1, "{x:?} {y:?}");
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn canal_oculto_nao_conta_em_lugar_nenhum() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (id, c) = conta(&a, &e, "fora").await;
    let (admin, c_admin) = conta(&a, &e, "adm").await;
    assert_eq!(administradores(&e, &[admin], &[]).await.0, 204);
    let corpo = json!({ "nome": "Escondido", "grupo_leitura": "rede" });
    let grupo = criar(&e, "/categorias", corpo).await;
    let corpo = json!({ "categoria_id": grupo, "nome": "oculto", "grupo_leitura": null });
    let canal = criar(&e, "/canais", corpo).await;
    let corpo = json!({ "tipo": "doc", "canal_id": canal, "titulo": "t", "conteudo": "palavra-rara-escondida" });
    assert_eq!(e.status("POST", "/documentos", corpo).await, 201);
    papel(&e, "Auditor", &["auditoria"], &[id], &[]).await;
    // Revelar num canal visível aparece para quem audita, mesmo sem poder revelar; no oculto, não.
    let mut ids = Vec::new();
    for em in [1, canal] {
        let corpo = json!({ "tipo": "doc", "canal_id": em, "titulo": format!("senha em {em}"),
            "conteudo": format!("Senha: ||Valor-no-canal-{em}-x||"), "grupo_segredo": "equipe" });
        let (status, v, _) = e.pedir("POST", "/documentos", Some(corpo)).await;
        assert_eq!(status, 201, "{v}");
        let segredo = v["segredos"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(e.revelar(&segredo).await.0, 200);
        ids.push(segredo);
    }
    let v = c.get("/auditoria?acao=segredo.revelado").await.to_string();
    assert!(v.contains(&ids[0]) && !v.contains(&ids[1]), "{v}");
    for quem in [&c, &c_admin] {
        for rota in ["/canais", "/documentos", "/feed", "/auditoria?limite=200"] {
            let v = quem.get(rota).await.to_string();
            assert!(
                !v.contains("oculto") && !v.contains("Escondido"),
                "{rota}: {v}"
            );
        }
        let v = quem.get("/auditoria?limite=200").await.to_string();
        assert!(!v.contains(&format!("canal:{canal}\"")), "{v}");
    }
    // Cadastrar um valor que só está escrito lá não conta que existe.
    let corpo = json!({ "rotulo": "r", "tipo": "senha", "grupo_leitura": "equipe", "valor": "palavra-rara-escondida" });
    let beto = Cliente::ad(&a, "beto").await;
    let (status, v, _) = beto.pedir("POST", "/segredos", Some(corpo)).await;
    assert_eq!(status, 201, "{v}");
    assert_eq!(v["encontrada_em"], json!([]));
    assert!(v.get("encontrada_em_outros").is_none(), "{v}");
    // A prévia de quem não vê o alvo não o revela.
    let nova = equipe(&e, "Nova", &[], &[id]).await;
    let corpo = json!({ "membros": [id], "responsaveis": [id] });
    let (_, v, _) = c
        .pedir("PUT", &format!("/equipes/{nova}"), Some(corpo))
        .await;
    assert!(!v.to_string().contains(&format!("\"{canal}\"")), "{v}");
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn ad_parado_suspende_so_o_que_veio_dele() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let ana = Cliente::ad(&a, "ana").await; // grupos equipe e rede
    let chefe = Cliente::ad(&a, "chefe").await;
    let id_ana: i64 = sqlx::query_scalar("SELECT id FROM usuarios WHERE login = 'ana'")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    let manual = equipe(&e, "Manual", &[id_ana], &[id_ana]).await;
    papel(&e, "Auditor", &["auditoria"], &[], &[manual]).await;
    criar(
        &e,
        "/categorias",
        json!({ "nome": "Pelo AD", "grupo_leitura": "rede" }),
    )
    .await;
    criar(
        &e,
        "/categorias",
        json!({ "nome": "À mão", "grupo_leitura": "Manual" }),
    )
    .await;
    assert_eq!(ana.confirmar("senha-ana").await, 204);
    let v = ana.segredo("Manual", "Valor-do-AD-123").await;
    assert_eq!(ana.revelar(&v).await.0, 200);
    assert_eq!(chefe.pedir("GET", "/papeis", None).await.0, 200);

    sqlx::query(
        "UPDATE usuarios SET conferido_em = now() - interval '61 minutes' WHERE tipo = 'pessoa'",
    )
    .execute(&a.raiz)
    .await
    .unwrap();
    let canais = ana.get("/canais").await.to_string();
    assert!(
        !canais.contains("Pelo AD") && canais.contains("À mão"),
        "{canais}"
    );
    assert_eq!(poderes(&ana).await, json!([]));
    assert_eq!(ana.revelar(&v).await.0, 404);
    assert_eq!(chefe.pedir("GET", "/papeis", None).await.0, 403);
    // A leitura e a escrita manuais seguem.
    ana.doc("continua", "texto").await;
    // Uma conferência que dá certo devolve tudo.
    crate::sincronia::sincronizar(&a.estado).await.unwrap();
    assert_eq!(ana.revelar(&v).await.0, 200);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn refazer_senha_derruba_e_avisa() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (id, c) = conta(&a, &e, "maria").await;
    let v = gravar(&e, "POST", &format!("/contas/{id}/senha"), json!({})).await;
    assert_eq!(c.pedir("GET", "/canais", None).await.0, 401);
    assert_eq!(c.confirmar(SENHA).await, 401);
    let inicial = v["senha_inicial"].as_str().unwrap();
    assert!(
        Cliente::entrar(&a, "/sessao/local", "maria", SENHA)
            .await
            .is_err()
    );
    let c = Cliente::entrar(&a, "/sessao/local", "maria", inicial)
        .await
        .unwrap();
    assert!(c.get("/sessao").await["senha_refeita_por"].is_string());
    // A emergência não tem a senha refeita pela tela, nem aparece na lista.
    let emergencia: i64 = sqlx::query_scalar("SELECT id FROM usuarios WHERE emergencia")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    let rota = format!("/contas/{emergencia}/senha");
    assert_eq!(e.status("POST", &rota, json!({})).await, 404);
    assert!(
        !e.get("/usuarios")
            .await
            .to_string()
            .contains(&format!("\"id\":{emergencia},"))
    );
    // Vencida, a senha inicial não entra.
    sqlx::query(
        "UPDATE senhas_contas SET vence_em = now() - interval '1 second' WHERE usuario_id = $1",
    )
    .bind(id)
    .execute(&a.raiz)
    .await
    .unwrap();
    assert!(
        Cliente::entrar(&a, "/sessao/local", "maria", inicial)
            .await
            .is_err()
    );
}

#[path = "testes_seguranca.rs"]
mod seguranca;
