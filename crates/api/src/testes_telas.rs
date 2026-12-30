//! O que as telas de permissão pedem à API além das gravações.

use super::*;

async fn emergencia(a: &Ambiente) -> Cliente {
    let c = Cliente::local(a).await;
    assert_eq!(c.confirmar(SENHA_LOCAL).await, 204);
    c
}

/// Conta local comum, já confirmada. Devolve (id, cliente).
async fn comum(a: &Ambiente, login: &str) -> (i64, Cliente) {
    conta_comum(a, login).await;
    let c = Cliente::entrar(a, "/sessao/local", login, SENHA_LOCAL)
        .await
        .unwrap();
    assert_eq!(c.confirmar(SENHA_LOCAL).await, 204);
    (c.get("/sessao").await["id"].as_i64().unwrap(), c)
}

async fn dar_administrador(e: &Cliente, usuarios: &[i64]) {
    let corpo = json!({ "nome": "Administrador", "usuarios": usuarios, "equipes": [],
        "poderes": ["pessoas", "canais", "espaco_ia", "auditoria", "agentes"] });
    let (status, v, _) = e.pedir("PUT", "/papeis/1", Some(corpo.clone())).await;
    if status == 409 {
        let mut corpo = corpo;
        corpo["previa"] = v["previa"]["previa"].clone();
        assert_eq!(e.status("PUT", "/papeis/1", corpo).await, 204);
    } else {
        assert_eq!(status, 204, "{v}");
    }
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn nivel_em_cada_grupo_e_canal() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let ana = Cliente::ad(&a, "ana").await;
    for (quem, nivel) in [(&e, 3), (&ana, 2)] {
        let v = quem.get("/canais").await;
        assert_eq!(v["categorias"][0]["nivel"], nivel, "{v}");
        assert_eq!(v["categorias"][0]["canais"][0]["nivel"], nivel, "{v}");
    }
    let v = e.get("/sessao").await;
    assert_eq!(v["emergencia"], true);
    assert!(v["id"].is_i64());
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn previa_diz_nomes_e_que_ha_efeito_escondido() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (adm, c_adm) = comum(&a, "adm").await;
    let (novo, _) = comum(&a, "novo").await;
    dar_administrador(&e, &[adm]).await;
    // Uma equipe que só alcança um grupo que o administrador não vê.
    let (_, v, _) = e
        .pedir("POST", "/equipes", Some(json!({ "nome": "Sigilo" })))
        .await;
    let sigilo = v["id"].as_i64().unwrap();
    criar(
        &e,
        "/categorias",
        json!({ "nome": "Oculto", "grupo_leitura": "Sigilo" }),
    )
    .await;
    let corpo = json!({ "membros": [novo], "responsaveis": [novo] });
    let (status, v, _) = c_adm
        .pedir("PUT", &format!("/equipes/{sigilo}"), Some(corpo))
        .await;
    assert_eq!(status, 409, "efeito escondido grava sem avisar: {v}");
    assert_eq!(v["previa"]["ocultos"], true);
    assert!(!v.to_string().contains("Oculto"), "{v}");
    // O que é visível vem com nome de pessoa e de lugar.
    let corpo =
        json!({ "itens": [{ "usuario": novo, "nivel": 1 }, { "usuario": adm, "nivel": 3 }] });
    let meu = criar(
        &c_adm,
        "/categorias",
        json!({ "nome": "Meu", "grupo_leitura": null }),
    )
    .await;
    let rota = format!("/categorias/{meu}/acessos");
    let (status, v, _) = c_adm.pedir("PUT", &rota, Some(corpo)).await;
    assert_eq!(status, 409, "{v}");
    let perde = v["previa"]["perde"].as_array().unwrap();
    assert!(
        perde
            .iter()
            .any(|i| i["pessoa"].is_string() && i["nome"].is_string()),
        "{v}"
    );
    assert_eq!(v["previa"]["ocultos"], false);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn grupo_do_ad_antes_de_confirmar() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let v = e.get("/ad/grupos/rede").await;
    assert_eq!(v["local"], "CN=rede,OU=Grupos,DC=exemplo");
    let (_, c) = comum(&a, "qualquer").await;
    assert_eq!(c.pedir("GET", "/ad/grupos/rede", None).await.0, 403);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn avisos_de_emergencia_novo_revelador_e_falta_de_administrador() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    assert_eq!(e.get("/avisos").await["sem_administrador_local"], true);
    let (adm, c_adm) = comum(&a, "adm").await;
    dar_administrador(&e, &[adm]).await;
    let v = c_adm.get("/avisos").await;
    assert_eq!(v["sem_administrador_local"], false);
    let texto = v["itens"].to_string();
    assert!(texto.contains("emergência"), "{texto}");
    // Quem responde pelo segredo sabe quando mais alguém passa a revelar.
    let (dono, c_dono) = comum(&a, "dono").await;
    let (colega, c_colega) = comum(&a, "colega").await;
    assert_eq!(c_colega.get("/avisos").await["itens"], json!([]));
    let (_, v, _) = e
        .pedir("POST", "/equipes", Some(json!({ "nome": "Time" })))
        .await;
    let time = v["id"].as_i64().unwrap();
    let corpo = json!({ "membros": [dono], "responsaveis": [dono] });
    assert!(
        e.pedir("PUT", &format!("/equipes/{time}"), Some(corpo))
            .await
            .0
            == 204
    );
    let id = c_dono.segredo("Time", "Valor-de-teste-991").await;
    let corpo = json!({ "membros": [dono, colega], "responsaveis": [dono] });
    let rota = format!("/equipes/{time}");
    let (status, v, _) = e.pedir("PUT", &rota, Some(corpo.clone())).await;
    if status == 409 {
        let mut corpo = corpo;
        corpo["previa"] = v["previa"]["previa"].clone();
        assert_eq!(e.status("PUT", &rota, corpo).await, 204);
    }
    let v = c_dono.get("/avisos").await["itens"].to_string();
    assert!(v.contains("switch"), "{id}: {v}");
    assert!(!v.contains("Valor-de-teste"), "{v}");
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn administrador_acha_o_segredo_que_nao_revela() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (adm, c_adm) = comum(&a, "adm").await;
    dar_administrador(&e, &[adm]).await;
    let ana = Cliente::ad(&a, "ana").await;
    let id = ana.segredo("rede", "Valor-da-rede-55").await;
    let v = c_adm.get("/segredos").await;
    let item = v["itens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == id.as_str())
        .expect("administrador precisa achar o segredo para mudar quem revela");
    assert_eq!(item["pode_revelar"], false);
    assert_eq!(item["responsavel"], false);
    assert_eq!(ana.get("/segredos").await["itens"][0]["responsavel"], true);
    let (_, c) = comum(&a, "fora").await;
    assert_eq!(c.get("/segredos").await["itens"], json!([]));
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn vinculo_so_confirma_com_o_local_que_a_pessoa_viu() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (_, v, _) = e
        .pedir("POST", "/equipes", Some(json!({ "nome": "Redes" })))
        .await;
    let rota = format!("/equipes/{}", v["id"]);
    let pendente = || async {
        e.get("/equipes").await["itens"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["nome"] == "Redes")
            .unwrap()["grupos_ad"][0]["pendente"]
            .clone()
    };
    let mut corpo = json!({ "membros": [], "responsaveis": [], "grupos_ad": ["rede"] });
    assert_eq!(e.status("PUT", &rota, corpo.clone()).await, 204);
    assert_eq!(pendente().await, true);
    corpo["locais"] = json!(["CN=outro,DC=exemplo"]);
    assert_eq!(e.status("PUT", &rota, corpo.clone()).await, 204);
    assert_eq!(pendente().await, true);
    corpo["locais"] = json!([e.get("/ad/grupos/rede").await["local"]]);
    let (status, v, _) = e.pedir("PUT", &rota, Some(corpo.clone())).await;
    if status == 409 {
        corpo["previa"] = v["previa"]["previa"].clone();
        assert_eq!(e.status("PUT", &rota, corpo).await, 204);
    }
    assert_eq!(pendente().await, false);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn parte_oculta_que_cresce_depois_da_previa_volta_a_perguntar() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (resp, c) = comum(&a, "resp").await;
    let (novo, _) = comum(&a, "novo").await;
    let (_, v, _) = e
        .pedir("POST", "/equipes", Some(json!({ "nome": "Time" })))
        .await;
    let rota = format!("/equipes/{}", v["id"]);
    let corpo = json!({ "membros": [], "responsaveis": [resp] });
    assert_eq!(e.status("PUT", &rota, corpo).await, 204);
    criar(
        &e,
        "/categorias",
        json!({ "nome": "Um", "grupo_leitura": "Time" }),
    )
    .await;
    let mut corpo = json!({ "membros": [novo], "responsaveis": [resp] });
    let (status, v, _) = c.pedir("PUT", &rota, Some(corpo.clone())).await;
    assert_eq!(status, 409, "{v}");
    corpo["previa"] = v["previa"]["previa"].clone();
    // Já havia efeito oculto; agora há mais, e a frase na tela é a mesma.
    criar(
        &e,
        "/categorias",
        json!({ "nome": "Dois", "grupo_leitura": "Time" }),
    )
    .await;
    let (status, v, _) = c.pedir("PUT", &rota, Some(corpo)).await;
    assert_eq!(status, 409, "confirmou o que não viu: {v}");
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn nome_de_equipe_e_de_grupo_vinculado_nao_se_confundem() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (_, v, _) = e
        .pedir("POST", "/equipes", Some(json!({ "nome": "Suporte" })))
        .await;
    let suporte = v["id"].as_i64().unwrap();
    let rota = format!("/equipes/{suporte}");
    let corpo = json!({ "membros": [], "responsaveis": [], "grupos_ad": ["suporte-n2"] });
    assert_eq!(e.status("PUT", &rota, corpo).await, 204);
    let (status, v, _) = e
        .pedir("POST", "/equipes", Some(json!({ "nome": "Suporte-N2" })))
        .await;
    assert_eq!(status, 422, "{v}");
    // O contrário: vincular um grupo com o nome de outra equipe.
    e.pedir("POST", "/equipes", Some(json!({ "nome": "Redes-N1" })))
        .await;
    let corpo = json!({ "membros": [], "responsaveis": [], "grupos_ad": ["redes-n1"] });
    assert_eq!(e.status("PUT", &rota, corpo).await, 422);
    // "Quem vê: suporte-n2" vai para a equipe que vem do grupo.
    let g = criar(
        &e,
        "/categorias",
        json!({ "nome": "Chamados", "grupo_leitura": "suporte-n2" }),
    )
    .await;
    let v = e.get(&format!("/categorias/{g}/acessos")).await;
    assert_eq!(v["itens"][0]["equipe"], suporte, "{v}");
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn primeira_subida_nunca_reaproveita_equipe_pelo_nome() {
    let a = ambiente().await;
    // Instalação que ainda não passou pela primeira subida, com uma equipe homônima de outrem.
    for sql in [
        "ALTER TABLE auditoria DISABLE TRIGGER ALL",
        "DELETE FROM auditoria WHERE acao = 'equipe.administradores'",
        "ALTER TABLE auditoria ENABLE TRIGGER ALL",
    ] {
        sqlx::query(sql).execute(&a.raiz).await.unwrap();
    }
    let antigas: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM equipes WHERE nome = 'Administradores'")
            .fetch_all(&a.raiz)
            .await
            .unwrap();
    crate::permissoes::preparar_administradores(&a.estado)
        .await
        .unwrap();
    let nova: i64 = sqlx::query_scalar(
        "SELECT substr(objeto, 8)::bigint FROM auditoria WHERE acao = 'equipe.administradores'",
    )
    .fetch_one(&a.raiz)
    .await
    .unwrap();
    assert!(
        !antigas.is_empty() && !antigas.contains(&nova),
        "{antigas:?} {nova}"
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn entrada_em_andamento_nao_sobrevive_a_senha_refeita() {
    let a = ambiente().await;
    let (id, c) = comum(&a, "alvo").await;
    drop(c);
    // Segura a auditoria: a entrada para depois de conferir a senha antiga.
    let mut tx = a.raiz.begin().await.unwrap();
    sqlx::query("LOCK TABLE auditoria IN EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await
        .unwrap();
    let entrada = async { Cliente::entrar(&a, "/sessao/local", "alvo", SENHA_LOCAL).await };
    let refazer = async {
        let mut esperando = 0i64;
        while esperando == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            esperando = sqlx::query_scalar(
                "SELECT count(*) FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event_type = 'Lock'",
            )
            .fetch_one(&a.raiz)
            .await
            .unwrap();
        }
        // O que "refazer senha" faz: troca o hash, confirma e derruba as sessões.
        sqlx::query("UPDATE senhas_contas SET hash = hash || 'x', vence_em = now() + interval '1 day' WHERE usuario_id = $1")
            .bind(id)
            .execute(&a.raiz)
            .await
            .unwrap();
        crate::sessao::derrubar(&a.estado, id);
        tx.commit().await.unwrap();
    };
    let (entrou, ()) = tokio::join!(entrada, refazer);
    assert!(entrou.is_err(), "a sessão da senha antiga continua aberta");
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn login_da_emergencia_igual_ao_de_conta_comum_ainda_entra() {
    let a = ambiente().await;
    conta_comum(&a, "local").await;
    assert_eq!(
        Cliente::local(&a).await.get("/sessao").await["emergencia"],
        true
    );
}
