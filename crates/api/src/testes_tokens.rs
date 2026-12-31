//! docs/identidade.md, entrega 2: tokens, identidades de IA, as duas chaves e sessões.

use super::*;

pub(super) struct Portador {
    app: Router,
    token: String,
}

impl Portador {
    pub(super) async fn pedir(
        &self,
        metodo: &str,
        rota: &str,
        corpo: Value,
    ) -> (StatusCode, Value) {
        let corpo = match corpo {
            Value::Null => Body::empty(),
            v => Body::from(v.to_string()),
        };
        let pedido = Request::builder()
            .method(metodo)
            .uri(format!("/api{rota}"))
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header(header::CONTENT_TYPE, "application/json")
            .body(corpo)
            .unwrap();
        let r = self.app.clone().oneshot(pedido).await.unwrap();
        let status = r.status();
        let bytes = axum::body::to_bytes(r.into_body(), 1 << 22).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    pub(super) async fn status(&self, metodo: &str, rota: &str, corpo: Value) -> u16 {
        self.pedir(metodo, rota, corpo).await.0.as_u16()
    }
}

pub(super) async fn token(a: &Ambiente, quem: &Cliente, corpo: Value) -> (i64, Portador) {
    let (status, v, _) = quem.pedir("POST", "/tokens", Some(corpo)).await;
    assert_eq!(status, 201, "{v}");
    let t = Portador {
        app: a.app.clone(),
        token: v["token"].as_str().unwrap().to_string(),
    };
    (v["id"].as_i64().unwrap(), t)
}

pub(super) fn programa(escopos: &[&str]) -> Value {
    json!({ "nome": "script", "quem": "programa", "escopos": escopos })
}

fn pagina(canal: i64, titulo: &str) -> Value {
    json!({ "tipo": "doc", "canal_id": canal, "titulo": titulo, "conteudo": "texto" })
}

pub(super) async fn confirmado(a: &Ambiente) -> Cliente {
    let c = Cliente::local(a).await;
    assert_eq!(c.confirmar(SENHA_LOCAL).await, 204);
    c
}

pub(super) async fn chaves(
    admin: &Cliente,
    le_humanos: bool,
    escreve: bool,
    canais: &[i64],
) -> StatusCode {
    let corpo = json!({ "le_humanos": le_humanos, "escreve": escreve, "canais": canais });
    admin.status("PUT", "/ia/chaves", corpo).await
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn token_nunca_pode_mais_que_o_escopo_e_o_dono() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    // Criar token pede a senha; escopo desconhecido ou vazio e validade longa são recusados.
    assert_eq!(
        ana.status("POST", "/tokens", programa(&["humanos:ler"]))
            .await,
        428
    );
    assert_eq!(ana.confirmar("senha-ana").await, 204);
    for ruim in [
        programa(&[]),
        programa(&["admin"]),
        json!({ "nome": "x", "quem": "programa", "escopos": ["humanos:ler"], "dias": 366 }),
    ] {
        assert_eq!(ana.status("POST", "/tokens", ruim).await, 422);
    }
    // Sem o poder `agentes` não se cria IA.
    let ia = json!({ "nome": "ajudante", "quem": "ia" });
    assert_eq!(ana.status("POST", "/tokens", ia).await, 403);

    let doc = ana.doc("de ana", "texto").await;
    let (id, le) = token(&a, &ana, programa(&["humanos:ler"])).await;
    assert!(le.token.starts_with("lastro_"));
    let guardado: String = sqlx::query_scalar("SELECT hash FROM tokens WHERE id = $1")
        .bind(id)
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    assert!(guardado.len() == 64 && !le.token.contains(&guardado));
    assert_eq!(
        le.status("GET", &format!("/documentos/{doc}"), Value::Null)
            .await,
        200
    );
    assert_eq!(le.status("POST", "/documentos", pagina(1, "n")).await, 403);
    // Só no cabeçalho: no endereço não vale.
    let anonimo = Cliente {
        app: a.app.clone(),
        cookie: None,
        csrf: None,
    };
    let no_endereco = format!("/documentos?access_token={}", le.token);
    assert_eq!(anonimo.pedir("GET", &no_endereco, None).await.0, 401);
    let falso = Portador {
        app: a.app.clone(),
        token: "lastro_nada".into(),
    };
    assert_eq!(falso.status("GET", "/documentos", Value::Null).await, 401);

    // Escopo só da IA: nada do que é dos Humanos, mesmo sendo da própria pessoa.
    let (_, so_ia) = token(&a, &ana, programa(&["ia:ler", "ia:escrever"])).await;
    assert_eq!(
        so_ia
            .status("GET", &format!("/documentos/{doc}"), Value::Null)
            .await,
        404
    );
    let (_, v) = so_ia.pedir("GET", "/documentos", Value::Null).await;
    assert_eq!(v["itens"], json!([]));
    assert_eq!(
        so_ia.status("POST", "/documentos", pagina(1, "n")).await,
        404
    );

    let (id, escreve) = token(&a, &ana, programa(&["humanos:escrever"])).await;
    assert_eq!(
        escreve.status("POST", "/documentos", pagina(1, "n")).await,
        201
    );
    let (_, v) = escreve.pedir("GET", "/canais", Value::Null).await;
    assert!(v["categorias"][0]["grupo_leitura"].is_null(), "{v}");
    // Nem senha, nem permissão, nem token, nem auditoria, nem pessoas.
    let mut com_senha = pagina(1, "s");
    com_senha["conteudo"] = "Senha: ||Valor-do-token-1||".into();
    com_senha["grupo_segredo"] = "rede".into();
    assert_eq!(escreve.status("POST", "/documentos", com_senha).await, 422);
    for (metodo, rota) in [
        ("GET", "/config"),
        ("GET", "/usuarios"),
        ("GET", "/auditoria"),
        ("GET", "/segredos"),
        ("POST", "/segredos/00000000/revelar"),
        ("GET", "/equipes"),
        ("GET", "/tokens"),
        ("POST", "/tokens"),
        ("GET", "/sessoes"),
        ("GET", "/ia"),
        ("PUT", "/ia/chaves"),
        ("GET", "/sessao"),
        ("PUT", "/canais/1/acessos"),
        ("PUT", "/documentos/1/canal"),
        ("POST", "/categorias"),
    ] {
        assert_eq!(
            escreve.status(metodo, rota, json!({})).await,
            403,
            "{metodo} {rota}"
        );
    }
    let usos: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM auditoria WHERE acao = 'token.escrita' AND detalhes ->> 'token_id' = $1",
    )
    .bind(id.to_string())
    .fetch_one(&a.raiz)
    .await
    .unwrap();
    assert_eq!(usos, 1);
    let vazou: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM auditoria WHERE detalhes::text LIKE '%lastro\\_%')",
    )
    .fetch_one(&a.raiz)
    .await
    .unwrap();
    assert!(!vazou);

    // Perder a permissão vale no pedido seguinte.
    sqlx::query("DELETE FROM acessos")
        .execute(&a.raiz)
        .await
        .unwrap();
    assert_eq!(
        le.status("GET", &format!("/documentos/{doc}"), Value::Null)
            .await,
        404
    );
    assert_eq!(
        escreve.status("POST", "/documentos", pagina(1, "m")).await,
        404
    );

    // Revogado, vencido e dono desativado: 401. O token alheio não se revoga.
    let beto = Cliente::ad(&a, "beto").await;
    let rota = format!("/tokens/{id}");
    assert_eq!(beto.pedir("DELETE", &rota, None).await.0, 404);
    assert_eq!(ana.pedir("DELETE", &rota, None).await.0, 204);
    assert_eq!(escreve.status("GET", "/documentos", Value::Null).await, 401);
    sqlx::query("UPDATE tokens SET criado_em = now() - interval '2 days', expira_em = now() - interval '1 day' WHERE usado_em IS NOT NULL AND revogado_em IS NULL AND escopos = '{humanos:ler}'")
        .execute(&a.raiz)
        .await
        .unwrap();
    assert_eq!(le.status("GET", "/documentos", Value::Null).await, 401);
    assert_eq!(so_ia.status("GET", "/documentos", Value::Null).await, 200);
    sqlx::query(
        "SELECT definir_usuario_ativo(id, false, 'teste') FROM usuarios WHERE login = 'ana'",
    )
    .execute(&a.raiz)
    .await
    .unwrap();
    assert_eq!(so_ia.status("GET", "/documentos", Value::Null).await, 401);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn ia_so_le_os_humanos_com_a_chave_e_nunca_escreve_neles() {
    let a = ambiente().await;
    let admin = confirmado(&a).await;
    let ana = Cliente::ad(&a, "ana").await;
    let aberto = ana.doc("isca aberta", "isca no texto").await;
    let fechado = json!({ "categoria_id": 1, "nome": "isca-fechado", "grupo_leitura": "rede" });
    let fechado = criar(&admin, "/canais", fechado).await;
    // Só quem gerencia o canal restrito o marca para a IA.
    sqlx::query(
        "INSERT INTO acessos (canal_id, usuario_id, nivel)
         SELECT $1, id, 3 FROM usuarios WHERE emergencia ON CONFLICT DO NOTHING",
    )
    .bind(fechado)
    .execute(&a.raiz)
    .await
    .unwrap();
    let (status, v, _) = ana
        .pedir("POST", "/documentos", Some(pagina(fechado, "isca fechada")))
        .await;
    assert_eq!(status, 201, "{v}");
    let restrito = v["id"].as_i64().unwrap();
    let (_, ia) = token(&a, &admin, json!({ "nome": "ajudante", "quem": "ia" })).await;

    // Chave desligada (padrão): o espaço Humanos não existe em rota nenhuma.
    for (metodo, rota) in crate::ROTAS {
        for id in [aberto, restrito, 1, fechado] {
            let rota = rota.replace("{id}", &id.to_string());
            let rota = rota.replace("{numero}", "1");
            let rota = match rota.as_str() {
                r if r.ends_with("/diff") => format!("{r}?de=1&ate=1"),
                "/documentos" if *metodo == "get" => "/documentos?q=isca".into(),
                _ => rota,
            };
            let corpo = json!({ "tipo": "doc", "canal_id": 1, "titulo": "t", "conteudo": "c",
                "base_numero": 1, "numero": 1, "arquivado": true, "nome": "x", "categoria_id": 1,
                "grupo_leitura": null });
            let (status, v) = ia.pedir(&metodo.to_uppercase(), &rota, corpo).await;
            assert!(!v.to_string().contains("isca"), "{metodo} {rota}: {v}");
            if *metodo != "get" {
                assert!(!status.is_success(), "{metodo} {rota}: {status} {v}");
            }
        }
    }
    // A varredura de todas as rotas gasta o limite por minuto do token: daqui em diante, outro.
    let (_, ia) = token(
        &a,
        &admin,
        json!({ "nome": "ajudante de depois", "quem": "ia" }),
    )
    .await;
    let ver = |id: i64| format!("/documentos/{id}");
    assert_eq!(ia.status("GET", &ver(aberto), Value::Null).await, 404);
    assert_eq!(ia.status("POST", "/documentos", pagina(1, "n")).await, 404);

    // Ligar pede a senha e libera os abertos; restrito só marcado.
    let outra = Cliente::local(&a).await;
    assert_eq!(chaves(&outra, true, true, &[]).await, 428);
    assert_eq!(chaves(&ana, true, true, &[]).await, 403);
    assert_eq!(chaves(&admin, true, true, &[]).await, 204);
    assert_eq!(ia.status("GET", &ver(aberto), Value::Null).await, 200);
    assert_eq!(ia.status("GET", &ver(restrito), Value::Null).await, 404);
    assert_eq!(admin.get("/ia").await["paginas"], 1);
    assert_eq!(chaves(&admin, true, true, &[fechado]).await, 204);
    assert_eq!(ia.status("GET", &ver(restrito), Value::Null).await, 200);
    assert_eq!(admin.get("/ia").await["paginas"], 2);

    // Escrever no espaço Humanos é recusado com qualquer chave.
    for escreve in [true, false] {
        assert_eq!(chaves(&admin, true, escreve, &[fechado]).await, 204);
        for canal in [1, fechado] {
            assert_eq!(
                ia.status("POST", "/documentos", pagina(canal, "n")).await,
                403
            );
        }
        let edicao = json!({ "base_numero": 1, "titulo": "t", "conteudo": "c" });
        let rota = format!("/documentos/{aberto}/revisoes");
        assert_eq!(ia.status("POST", &rota, edicao).await, 403);
        let rota = format!("/documentos/{aberto}/arquivado");
        assert_eq!(
            ia.status("PUT", &rota, json!({ "arquivado": true })).await,
            403
        );
        let grupo = json!({ "nome": "meu", "grupo_leitura": null });
        assert_eq!(ia.status("POST", "/categorias", grupo).await, 403);
        let canal = json!({ "categoria_id": 1, "nome": "meu", "grupo_leitura": null });
        assert_eq!(ia.status("POST", "/canais", canal).await, 403);
    }
    // Desligar a leitura some com o marcado também.
    assert_eq!(chaves(&admin, false, true, &[fechado]).await, 204);
    assert_eq!(ia.status("GET", &ver(restrito), Value::Null).await, 404);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn ia_organiza_o_proprio_espaco_dentro_dos_limites() {
    let a = ambiente().await;
    let admin = confirmado(&a).await;
    let (grupo_admin, canal_admin) = espaco_ia(&admin, "do-admin").await;
    let doc_admin =
        json!({ "tipo": "doc", "canal_id": canal_admin, "titulo": "do admin", "conteudo": "c" });
    let (_, v, _) = admin.pedir("POST", "/documentos", Some(doc_admin)).await;
    let doc_admin = v["id"].as_i64().unwrap();
    let (_, ia) = token(&a, &admin, json!({ "nome": "ajudante", "quem": "ia" })).await;

    let grupo = json!({ "nome": "Projetos", "espaco": "ia", "grupo_leitura": null });
    let (status, v) = ia.pedir("POST", "/categorias", grupo.clone()).await;
    assert_eq!(status, 201, "{v}");
    let grupo = v["id"].as_i64().unwrap();
    // Nome parecido volta com a lista; insistindo, cria.
    let mut parecido = json!({ "nome": "Projeto", "espaco": "ia", "grupo_leitura": null });
    let (status, v) = ia.pedir("POST", "/categorias", parecido.clone()).await;
    assert_eq!(
        (status.as_u16(), &v["parecidos"][0]["nome"]),
        (409, &json!("Projetos"))
    );
    parecido["mesmo_assim"] = true.into();
    assert_eq!(ia.status("POST", "/categorias", parecido).await, 201);
    let canal = json!({ "categoria_id": grupo, "nome": "notas", "grupo_leitura": null });
    let (status, v) = ia.pedir("POST", "/canais", canal).await;
    assert_eq!(status, 201, "{v}");
    let canal = v["id"].as_i64().unwrap();
    let (status, v) = ia
        .pedir("POST", "/documentos", pagina(canal, "minha"))
        .await;
    assert_eq!(status, 201, "{v}");
    let minha = v["id"].as_i64().unwrap();
    // Chave de formato conhecido não entra, nem em nome de grupo ou canal.
    let chave = format!("ghp_{}", "a8Kd03LmQz7RtY2vWx5BnC1pHs9GfJ4eUi6o");
    let mut com_chave = pagina(canal, "outra");
    com_chave["conteudo"] = format!("export GH={chave}").into();
    for (rota, corpo) in [
        ("/documentos", com_chave),
        (
            "/categorias",
            json!({ "nome": chave, "espaco": "ia", "grupo_leitura": null }),
        ),
        (
            "/canais",
            json!({ "categoria_id": grupo, "nome": chave, "grupo_leitura": null }),
        ),
    ] {
        let (status, v) = ia.pedir("POST", rota, corpo).await;
        assert_eq!(
            (status.as_u16(), &v["motivo"]),
            (422, &json!("chave")),
            "{rota}"
        );
        assert!(!v.to_string().contains(&chave));
    }
    let lida = admin.get(&format!("/documentos/{minha}")).await;
    assert_eq!(
        (&lida["autor"]["nome"], &lida["autor"]["ia"]),
        (&json!("ajudante"), &json!(true))
    );
    assert_eq!(lida["estado_revisao"], "nao_revisado");

    // Arquiva só o que criou; não move, não cria senha, não vê pessoas nem auditoria.
    let arquivar = json!({ "arquivado": true });
    let rota = format!("/documentos/{doc_admin}/arquivado");
    assert_eq!(ia.status("PUT", &rota, arquivar.clone()).await, 403);
    let corpo = json!({ "categoria_id": grupo_admin, "nome": "do-admin", "grupo_leitura": null, "arquivado": true });
    assert_eq!(
        ia.status("PUT", &format!("/canais/{canal_admin}"), corpo)
            .await,
        403
    );
    let corpo = json!({ "nome": "IA do-admin", "grupo_leitura": null, "arquivada": true });
    assert_eq!(
        ia.status("PUT", &format!("/categorias/{grupo_admin}"), corpo)
            .await,
        403
    );
    let rota = format!("/documentos/{minha}/arquivado");
    assert_eq!(ia.status("PUT", &rota, arquivar).await, 204);
    let rota = format!("/documentos/{minha}/canal");
    assert_eq!(
        ia.status("PUT", &rota, json!({ "canal_id": canal_admin }))
            .await,
        403
    );
    let mut com_senha = pagina(canal, "s");
    com_senha["conteudo"] = "Senha: ||Valor-da-ia-123||".into();
    assert_eq!(ia.status("POST", "/documentos", com_senha).await, 422);
    for rota in ["/usuarios", "/auditoria", "/segredos"] {
        assert_eq!(ia.status("GET", rota, Value::Null).await, 403, "{rota}");
    }
    // Fora das listas de pessoas e dos papéis.
    let id_ia: i64 = sqlx::query_scalar("SELECT id FROM usuarios WHERE ia")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    assert!(
        !admin
            .get("/usuarios")
            .await
            .to_string()
            .contains("ajudante")
    );
    let (_, v, _) = admin
        .pedir("POST", "/equipes", Some(json!({ "nome": "e" })))
        .await;
    let rota = format!("/equipes/{}", v["id"]);
    let equipe = json!({ "membros": [id_ia], "responsaveis": [] });
    assert_eq!(admin.status("PUT", &rota, equipe).await, 422);

    // Limites por identidade.
    let rota = format!("/ia/{id_ia}");
    let limites = json!({ "limite_grupos": 2, "limite_canais": 1 });
    assert_eq!(admin.status("PUT", &rota, limites).await, 204);
    let grupo = json!({ "nome": "Zebra", "espaco": "ia", "grupo_leitura": null });
    assert_eq!(ia.status("POST", "/categorias", grupo).await, 429);
    let outro = json!({ "categoria_id": grupo_admin, "nome": "zebra", "grupo_leitura": null });
    assert_eq!(ia.status("POST", "/canais", outro).await, 429);
    // Grupo apagado não conta.
    for (apagar, esperado) in [(true, 201), (false, 429)] {
        sqlx::query("UPDATE categorias SET apagada_em = CASE WHEN $1 THEN now() END WHERE criado_por = $2 AND nome <> 'Zebra'")
            .bind(apagar)
            .bind(id_ia)
            .execute(&a.raiz)
            .await
            .unwrap();
        let nome = if apagar { "Zebra" } else { "Quilha" };
        let grupo = json!({ "nome": nome, "espaco": "ia", "grupo_leitura": null });
        assert_eq!(ia.status("POST", "/categorias", grupo).await, esperado);
    }
    assert_eq!(
        admin
            .status("PUT", &rota, json!({ "limite_escritas": 0 }))
            .await,
        204
    );
    assert_eq!(
        ia.status("POST", "/documentos", pagina(canal, "n")).await,
        429
    );
    assert_eq!(
        admin
            .status("PUT", &rota, json!({ "limite_escritas": 1000 }))
            .await,
        204
    );

    // Arquivar o período: só o que é dela.
    let periodo = json!({ "de": "2000-01-01", "ate": "2999-01-01" });
    let (status, v, _) = admin
        .pedir("POST", &format!("{rota}/arquivar"), Some(periodo))
        .await;
    assert_eq!(status, 200, "{v}");
    let admin_vivo: bool =
        sqlx::query_scalar("SELECT arquivado_em IS NULL FROM documentos WHERE id = $1")
            .bind(doc_admin)
            .fetch_one(&a.raiz)
            .await
            .unwrap();
    assert!(admin_vivo);

    // Escrita desligada pausa; pausar a identidade é 401; token novo derruba o antigo.
    assert_eq!(chaves(&admin, false, false, &[]).await, 204);
    assert_eq!(
        ia.status("POST", "/documentos", pagina(canal, "p")).await,
        403
    );
    let grupo = json!({ "nome": "Outro assunto", "espaco": "ia", "grupo_leitura": null });
    assert_eq!(ia.status("POST", "/categorias", grupo).await, 403);
    assert_eq!(
        ia.status("GET", &format!("/documentos/{minha}"), Value::Null)
            .await,
        200
    );
    assert_eq!(
        admin.status("PUT", &rota, json!({ "ativa": false })).await,
        204
    );
    assert_eq!(ia.status("GET", "/documentos", Value::Null).await, 401);
    assert_eq!(
        admin.status("PUT", &rota, json!({ "ativa": true })).await,
        204
    );
    let novo = json!({ "nome": "ajudante", "quem": "ia", "ia": id_ia });
    token(&a, &admin, novo).await;
    assert_eq!(ia.status("GET", "/documentos", Value::Null).await, 401);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn sessoes_se_listam_e_encerram_so_as_proprias() {
    let a = ambiente().await;
    let um = Cliente::ad(&a, "ana").await;
    let dois = Cliente::ad(&a, "ana").await;
    let tres = Cliente::ad(&a, "ana").await;
    let beto = Cliente::ad(&a, "beto").await;
    let itens = um.get("/sessoes").await["itens"].clone();
    assert_eq!(itens.as_array().unwrap().len(), 3);
    let outra = itens
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["esta"] == false)
        .unwrap();
    let rota = format!("/sessoes/{}", outra["id"].as_str().unwrap());
    assert_eq!(beto.pedir("DELETE", &rota, None).await.0, 404);
    assert_eq!(um.pedir("DELETE", &rota, None).await.0, 204);
    assert_eq!(
        um.get("/sessoes").await["itens"].as_array().unwrap().len(),
        2
    );
    assert_eq!(um.pedir("DELETE", "/sessoes", None).await.0, 204);
    for c in [&dois, &tres] {
        assert_eq!(c.pedir("GET", "/sessao", None).await.0, 401);
    }
    assert_eq!(um.pedir("GET", "/sessao", None).await.0, 200);
    assert_eq!(beto.pedir("GET", "/sessao", None).await.0, 200);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn outras_recusas_de_token_e_de_quem_cuida_da_ia() {
    let a = ambiente().await;
    let admin = confirmado(&a).await;
    let ana = Cliente::ad(&a, "ana").await;
    assert_eq!(ana.confirmar("senha-ana").await, 204);
    let (id_ia, ia) = token(&a, &admin, json!({ "nome": "ajudante", "quem": "ia" })).await;
    // Sem o poder `agentes`: nem vê, nem revoga, nem ajusta a IA.
    assert_eq!(ana.pedir("GET", "/ia", None).await.0, 403);
    assert_eq!(
        ana.pedir("DELETE", &format!("/tokens/{id_ia}"), None)
            .await
            .0,
        404
    );
    assert_eq!(
        ana.status("PUT", "/ia/1", json!({ "ativa": false })).await,
        403
    );
    let periodo = json!({ "de": "2000-01-01", "ate": "2999-01-01" });
    assert_eq!(ana.status("POST", "/ia/1/arquivar", periodo).await, 403);
    assert_eq!(ana.get("/tokens").await["itens"], json!([]));
    // Canal que quem pede não gerencia não se marca.
    assert_eq!(chaves(&admin, true, true, &[999_999]).await, 404);

    // Pessoa do AD: sem conferência em dia, ou fora do grupo de acesso, o token para.
    let (_, t) = token(&a, &ana, programa(&["humanos:ler"])).await;
    sqlx::query(
        "UPDATE usuarios SET conferido_em = now() - interval '2 hours' WHERE login = 'ana'",
    )
    .execute(&a.raiz)
    .await
    .unwrap();
    assert_eq!(t.status("GET", "/documentos", Value::Null).await, 401);
    a.ad.mudar("ana", |p| p.grupos = vec!["outros".into()]);
    crate::sincronia::sincronizar(&a.estado).await.unwrap();
    assert_eq!(t.status("GET", "/documentos", Value::Null).await, 401);

    // Limite de pedidos por token.
    for _ in 0..300 {
        assert_eq!(ia.status("GET", "/feed", Value::Null).await, 200);
    }
    assert_eq!(ia.status("GET", "/feed", Value::Null).await, 429);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn senha_refeita_trocada_ou_conta_desativada_revoga_os_tokens() {
    let a = ambiente().await;
    let admin = confirmado(&a).await;
    let conta = json!({ "login": "colega", "nome": "Colega" });
    let (status, v, _) = admin.pedir("POST", "/contas", Some(conta)).await;
    assert_eq!(status, 201, "{v}");
    let id = v["id"].as_i64().unwrap();
    let mut senha = v["senha_inicial"].as_str().unwrap().to_string();
    async fn entrar(a: &Ambiente, senha: &str) -> Cliente {
        Cliente::entrar(a, "/sessao/local", "colega", senha)
            .await
            .unwrap()
    }
    // Entra com a senha dada, escolhe outra e devolve um token novo.
    async fn novo_token(a: &Ambiente, senha: &mut String, nova: &str) -> Portador {
        let c = entrar(a, senha).await;
        let troca = json!({ "atual": senha.as_str(), "nova": nova });
        assert_eq!(c.status("POST", "/sessao/senha", troca).await, 204);
        *senha = nova.into();
        assert_eq!(c.confirmar(nova).await, 204);
        token(a, &c, programa(&["humanos:ler"])).await.1
    }
    async fn vale(t: &Portador) -> u16 {
        t.status("GET", "/documentos", Value::Null).await
    }

    let t = novo_token(&a, &mut senha, "primeira-senha-comprida").await;
    assert_eq!(vale(&t).await, 200);
    let c = entrar(&a, &senha).await;
    let troca = json!({ "atual": senha.as_str(), "nova": "segunda-senha-comprida" });
    assert_eq!(c.status("POST", "/sessao/senha", troca).await, 204);
    senha = "segunda-senha-comprida".into();
    assert_eq!(vale(&t).await, 401);

    let t = novo_token(&a, &mut senha, "terceira-senha-comprida").await;
    let rota = format!("/contas/{id}/senha");
    let (status, v, _) = admin.pedir("POST", &rota, None).await;
    assert_eq!(status, 200, "{v}");
    senha = v["senha_inicial"].as_str().unwrap().to_string();
    assert_eq!(vale(&t).await, 401);

    let t = novo_token(&a, &mut senha, "quarta-senha-comprida").await;
    let rota = format!("/contas/{id}/ativa");
    for ativa in [false, true] {
        assert_eq!(
            admin.status("PUT", &rota, json!({ "ativa": ativa })).await,
            204
        );
    }
    // Reativar não ressuscita.
    assert_eq!(vale(&t).await, 401);

    // A conta de emergência, trocando pelo painel.
    let (_, t) = token(&a, &admin, programa(&["humanos:ler"])).await;
    let troca = json!({ "atual": SENHA_LOCAL, "nova": "outra-senha-da-emergencia" });
    assert_eq!(admin.status("POST", "/sessao/senha", troca).await, 204);
    assert_eq!(vale(&t).await, 401);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn token_de_ia_so_sai_para_quem_ve_o_que_ela_le() {
    let a = ambiente().await;
    let admin = confirmado(&a).await;
    let ana = Cliente::ad(&a, "ana").await;
    assert_eq!(ana.confirmar("senha-ana").await, 204);
    let (_, v, _) = admin
        .pedir(
            "POST",
            "/tokens",
            Some(json!({ "nome": "velha", "quem": "ia" })),
        )
        .await;
    assert!(v["token"].is_string(), "{v}");
    let velha: i64 = sqlx::query_scalar("SELECT id FROM usuarios WHERE ia")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    let nova = json!({ "nome": "nova", "quem": "ia" });
    let trocar = json!({ "nome": "velha", "quem": "ia", "ia": velha });

    // Só `agentes` não basta.
    sqlx::query(
        "WITH p AS (INSERT INTO papeis (nome, poderes) VALUES ('cuida', ARRAY['agentes']) RETURNING id)
         INSERT INTO atribuicoes (papel_id, usuario_id) SELECT p.id, u.id FROM p, usuarios u
         WHERE u.login = 'ana'",
    )
    .execute(&a.raiz)
    .await
    .unwrap();
    for corpo in [&nova, &trocar] {
        assert_eq!(ana.status("POST", "/tokens", corpo.clone()).await, 403);
    }
    sqlx::query("UPDATE papeis SET poderes = ARRAY['agentes', 'espaco_ia'] WHERE nome = 'cuida'")
        .execute(&a.raiz)
        .await
        .unwrap();

    // Canal marcado que ela não vê.
    let fechado = json!({ "categoria_id": 1, "nome": "so-outros", "grupo_leitura": "outros" });
    let fechado = criar(&admin, "/canais", fechado).await;
    sqlx::query("INSERT INTO ia_canais (canal_id) VALUES ($1)")
        .bind(fechado)
        .execute(&a.raiz)
        .await
        .unwrap();
    for corpo in [&nova, &trocar] {
        assert_eq!(ana.status("POST", "/tokens", corpo.clone()).await, 403);
    }
    sqlx::query("DELETE FROM ia_canais")
        .execute(&a.raiz)
        .await
        .unwrap();
    for corpo in [nova, trocar] {
        assert_eq!(ana.status("POST", "/tokens", corpo).await, 201);
    }
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn token_reconfere_apos_a_fila_e_revogacao_fica() {
    let a = ambiente().await;
    let admin = confirmado(&a).await;
    let (id, t) = token(&a, &admin, programa(&["humanos:escrever"])).await;
    let sessao = crate::identidade::ApiTokenProvider
        .autenticar(&a.estado, &t.token, "POST", "/documentos")
        .await
        .unwrap();
    let mut revogacao = a.raiz.begin().await.unwrap();
    crate::fila::exclusiva(&mut revogacao).await.unwrap();
    let estado = a.estado.clone();
    let gravacao = tokio::spawn(async move {
        let mut tx = estado.cfg.pool.begin().await.unwrap();
        crate::fila::entre_mudancas(&mut tx).await.unwrap();
        crate::acesso::Visao::ler(&mut tx, &sessao).await
    });
    sqlx::query("UPDATE tokens SET revogado_em = now() WHERE id = $1")
        .bind(id)
        .execute(&mut *revogacao)
        .await
        .unwrap();
    revogacao.commit().await.unwrap();
    assert!(matches!(
        gravacao.await.unwrap(),
        Err(crate::Erro::NaoAutenticado)
    ));
    assert!(
        sqlx::query("UPDATE tokens SET revogado_em = NULL WHERE id = $1")
            .bind(id)
            .execute(&a.estado.cfg.pool)
            .await
            .is_err()
    );

    let eventos: Vec<(String, bool, bool)> = sqlx::query_as(
        "SELECT acao, ator_id IS NOT NULL, NOT (detalhes ?| ARRAY['token', 'hash'])
         FROM auditoria WHERE objeto = 'token:' || $1 ORDER BY seq",
    )
    .bind(id.to_string())
    .fetch_all(&a.raiz)
    .await
    .unwrap();
    assert_eq!(
        eventos,
        [
            ("token.criado".into(), true, true),
            ("token.revogado".into(), false, true),
        ]
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn arquivo_de_emergencia_revoga_so_depois_da_primeira_subida() {
    let a = ambiente().await;
    let admin = confirmado(&a).await;
    let (_, t) = token(&a, &admin, programa(&["humanos:ler"])).await;
    let conta = a.estado.cfg.local.as_ref().unwrap();
    for _ in 0..2 {
        crate::sessao::conferir_arquivo_local(&a.estado.cfg.pool, conta)
            .await
            .unwrap();
        assert_eq!(t.status("GET", "/documentos", Value::Null).await, 200);
    }
    let nova = ContaLocal {
        login: conta.login.clone(),
        hash: crate::sessao::hash_senha("outra-senha-de-emergencia").unwrap(),
    };
    crate::sessao::conferir_arquivo_local(&a.estado.cfg.pool, &nova)
        .await
        .unwrap();
    assert_eq!(t.status("GET", "/documentos", Value::Null).await, 401);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn senha_cadastrada_depois_some_do_texto_antigo() {
    let a = ambiente().await;
    let admin = confirmado(&a).await;
    let senha = "Senha cadastrada depois 804!";
    let doc = admin.doc("Texto antigo", senha).await;
    sqlx::query(
        "INSERT INTO segredos (rotulo, tipo, caminho_cofre, grupo_leitura, criado_por,
             alterado_por, responsavel_id, impressoes)
         SELECT 'r', 'senha', 'teste-antigo', 'rede', id, id, id, $1 FROM usuarios WHERE emergencia",
    )
    .bind(vec![lastro_core::sanitizador::impressao(&a.estado.cfg.chave_hmac, senha).unwrap()])
    .execute(&a.raiz).await.unwrap();
    let (_, ia) = token(&a, &admin, json!({ "nome": "leitora", "quem": "ia" })).await;
    assert_eq!(chaves(&admin, true, true, &[]).await, 204);
    for rota in [format!("/documentos/{doc}"), "/canais/1/informacoes".into()] {
        let (status, resp) = ia.pedir("GET", &rota, Value::Null).await;
        assert_eq!(status, 200);
        assert!(resp.to_string().contains("…"), "{resp}");
        assert!(!resp.to_string().contains(senha));
    }
    let rota = format!("/documentos/{doc}");
    let ler = || ia.status("GET", &rota, Value::Null);
    let (a, b, c, d, e, f) = tokio::join!(ler(), ler(), ler(), ler(), ler(), ler());
    assert_eq!([a, b, c, d, e, f], [200; 6]);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn informacoes_pagina_por_bytes_sem_pular_documento() {
    let a = ambiente().await;
    let admin = confirmado(&a).await;
    let texto = char::from(92).to_string().repeat(490_000);
    let mut ids = Vec::new();
    for i in 0..3 {
        ids.push(admin.doc(&format!("Grande {i}"), &texto).await);
    }
    let mut antes = i64::MAX;
    for (posicao, id) in ids.into_iter().rev().enumerate() {
        let resp = admin
            .get(&format!("/canais/1/informacoes?antes={antes}"))
            .await;
        assert_eq!(resp["mais"], posicao < 2);
        let itens = resp["itens"].as_array().unwrap();
        assert_eq!(itens.len(), 1);
        assert_eq!(itens[0]["id"], id);
        antes = id;
    }
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn restricao_direta_ou_herdada_retira_a_liberacao_na_confirmacao() {
    let a = ambiente().await;
    let admin = confirmado(&a).await;
    let grupo = criar(
        &admin,
        "/categorias",
        json!({ "nome": "Equipe A", "grupo_leitura": null }),
    )
    .await;
    let canal = criar(
        &admin,
        "/canais",
        json!({ "nome": "Projeto", "categoria_id": grupo, "grupo_leitura": null }),
    )
    .await;
    token(&a, &admin, json!({ "nome": "leitora", "quem": "ia" })).await;
    let proibida = sqlx::query(
        "INSERT INTO acessos (canal_id, usuario_id, nivel) SELECT $1, id, 1 FROM usuarios WHERE ia",
    )
    .bind(canal)
    .execute(&a.estado.cfg.pool)
    .await
    .unwrap_err();
    assert_eq!(crate::erro::codigo(&proibida).as_deref(), Some("23514"));
    let equipe: i64 = sqlx::query_scalar("SELECT id FROM equipes WHERE nome = 'rede'")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    let marcado = || {
        sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT FROM ia_canais WHERE canal_id = $1)")
            .bind(canal)
            .fetch_one(&a.raiz)
    };
    for (rota, mut corpo, reabrir) in [
        (
            format!("/canais/{canal}"),
            json!({ "nome": "Projeto", "categoria_id": grupo, "grupo_leitura": "rede" }),
            json!({ "nome": "Projeto", "categoria_id": grupo, "grupo_leitura": null }),
        ),
        (
            format!("/canais/{canal}/acessos"),
            json!({ "itens": [{ "equipe": equipe, "nivel": 1 }] }),
            json!({ "propria": false, "itens": [] }),
        ),
        (
            format!("/categorias/{grupo}"),
            json!({ "nome": "Equipe A", "grupo_leitura": "rede" }),
            json!({ "nome": "Equipe A", "grupo_leitura": null }),
        ),
    ] {
        assert_eq!(chaves(&admin, true, true, &[canal]).await, 204);
        let (status, previa, _) = admin.pedir("PUT", &rota, Some(corpo.clone())).await;
        assert_eq!(status, 409, "{previa}");
        assert_eq!(previa["previa"]["ia_retirados"], 1);
        assert!(marcado().await.unwrap());
        corpo["previa"] = previa["previa"]["previa"].clone();
        assert_eq!(admin.status("PUT", &rota, corpo).await, 204);
        assert!(!marcado().await.unwrap());

        let mut reabrir = reabrir;
        let (status, previa, _) = admin.pedir("PUT", &rota, Some(reabrir.clone())).await;
        assert_eq!(status, 409, "{previa}");
        reabrir["previa"] = previa["previa"]["previa"].clone();
        assert_eq!(admin.status("PUT", &rota, reabrir).await, 204);
        assert!(!marcado().await.unwrap());
    }
    let eventos: Vec<(bool, bool)> = sqlx::query_as(
        "SELECT (detalhes ->> 'liberado')::boolean, ator_id IS NOT NULL FROM auditoria
         WHERE acao = 'ia.canal' AND objeto = $1 ORDER BY seq",
    )
    .bind(format!("canal:{canal}"))
    .fetch_all(&a.raiz)
    .await
    .unwrap();
    assert_eq!(eventos, [(true, true), (false, true)].repeat(3));

    async fn confirmar(admin: &Cliente, rota: &str, mut corpo: Value) {
        let (status, previa, _) = admin.pedir("PUT", rota, Some(corpo.clone())).await;
        if status == 409 {
            assert!(previa["previa"]["ia_retirados"].is_null(), "{previa}");
            corpo["previa"] = previa["previa"]["previa"].clone();
            assert_eq!(admin.status("PUT", rota, corpo).await, 204);
        } else {
            assert_eq!(status, 204, "{previa}");
        }
    }
    let rota_grupo = format!("/categorias/{grupo}/acessos");
    confirmar(
        &admin,
        &rota_grupo,
        json!({ "itens": [{ "equipe": equipe, "nivel": 2 }] }),
    )
    .await;
    assert_eq!(chaves(&admin, true, true, &[canal]).await, 204);
    confirmar(
        &admin,
        &rota_grupo,
        json!({ "itens": [{ "equipe": equipe, "nivel": 1 }] }),
    )
    .await;
    assert!(marcado().await.unwrap());

    let _ana = Cliente::ad(&a, "ana").await;
    let time: i64 =
        sqlx::query_scalar("INSERT INTO equipes (nome) VALUES ('Time local') RETURNING id")
            .fetch_one(&a.raiz)
            .await
            .unwrap();
    let ana: i64 = sqlx::query_scalar("SELECT id FROM usuarios WHERE login = 'ana'")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    confirmar(
        &admin,
        &format!("/equipes/{time}"),
        json!({ "membros": [ana], "responsaveis": [] }),
    )
    .await;
    confirmar(
        &admin,
        &rota_grupo,
        json!({ "itens": [{ "equipe": equipe, "nivel": 1 }, { "equipe": time, "nivel": 1 }] }),
    )
    .await;
    // Ana passa a depender só do time local, sem mudar a lista do canal.
    sqlx::query("UPDATE usuarios SET grupos_ad = '{}' WHERE id = $1")
        .bind(ana)
        .execute(&a.raiz)
        .await
        .unwrap();
    confirmar(
        &admin,
        &format!("/equipes/{time}"),
        json!({ "membros": [], "responsaveis": [] }),
    )
    .await;
    assert!(marcado().await.unwrap());

    confirmar(
        &admin,
        &format!("/canais/{canal}/acessos"),
        json!({ "itens": [{ "todos": true, "nivel": 1 }] }),
    )
    .await;
    assert!(marcado().await.unwrap());
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn falha_ao_revogar_no_ad_impede_atualizar_e_nao_para_as_outras_contas() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    let _beto = Cliente::ad(&a, "beto").await;
    assert_eq!(ana.confirmar("senha-ana").await, 204);
    let (_, t) = token(&a, &ana, programa(&["humanos:ler"])).await;
    sqlx::query(
        "UPDATE usuarios SET conferido_em = now() - interval '2 hours' WHERE tipo = 'pessoa'",
    )
    .execute(&a.raiz)
    .await
    .unwrap();
    sqlx::query("REVOKE UPDATE ON tokens FROM lastro_app")
        .execute(&a.raiz)
        .await
        .unwrap();
    a.ad.mudar("ana", |p| p.grupos.clear());
    crate::sincronia::sincronizar(&a.estado).await.unwrap();

    let contas: Vec<(String, bool)> = sqlx::query_as(
        "SELECT login, ad_fresco(u) FROM usuarios u WHERE login IN ('ana', 'beto') ORDER BY login",
    )
    .fetch_all(&a.raiz)
    .await
    .unwrap();
    assert_eq!(contas, [("ana".into(), false), ("beto".into(), true)]);
    sqlx::query("GRANT UPDATE ON tokens TO lastro_app")
        .execute(&a.raiz)
        .await
        .unwrap();
    crate::sincronia::sincronizar(&a.estado).await.unwrap();
    a.ad.mudar("ana", |p| p.grupos = vec!["equipe".into(), "rede".into()]);
    crate::sincronia::sincronizar(&a.estado).await.unwrap();
    assert_eq!(t.status("GET", "/documentos", Value::Null).await, 401);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn exportar_respeita_pessoa_escopos_e_canais() {
    let a = ambiente().await;
    let local = confirmado(&a).await;
    let ana = Cliente::ad(&a, "ana").await;
    let beto = Cliente::ad(&a, "beto").await;
    assert_eq!(beto.confirmar("senha-beto").await, 204);
    let grupo = criar(
        &local,
        "/categorias",
        json!({ "nome": "Exportação", "grupo_leitura": null }),
    )
    .await;
    let restrito = criar(
        &local,
        "/canais",
        json!({
            "categoria_id": grupo, "nome": "Canal Marcador Oculto", "grupo_leitura": "rede"
        }),
    )
    .await;
    let (_, ia) = espaco_ia(&local, "Canal Marcador IA").await;
    for (canal, titulo, texto, quem) in [
        (
            restrito,
            "Título Marcador Oculto",
            "Corpo Marcador Oculto",
            &ana,
        ),
        (ia, "Guia IA", "Corpo Marcador IA", &local),
        (
            1,
            "Guia aberto",
            "Corpo Marcador Aberto\nSenha: ||Segredo-Exportacao-42||",
            &ana,
        ),
    ] {
        let corpo = json!({ "canal_id": canal, "tipo": "doc", "titulo": titulo,
            "conteudo": texto, "grupo_segredo": "rede" });
        assert_eq!(quem.status("POST", "/documentos", corpo).await, 201);
    }
    for (canal, titulo) in [
        (1, "Senha: ver no cofre"),
        (restrito, "Palavra-chave: contrato"),
    ] {
        assert_eq!(
            ana.status("POST", "/documentos", pagina(canal, titulo))
                .await,
            201
        );
    }
    let (id_token, le) = token(&a, &beto, programa(&["humanos:ler", "ia:ler"])).await;
    let (_, incompleto) = token(&a, &beto, programa(&["humanos:ler"])).await;
    let (_, agente) = token(&a, &local, json!({ "nome": "Agente teste", "quem": "ia" })).await;
    assert_eq!(
        incompleto.status("GET", "/exportar", Value::Null).await,
        403
    );
    assert_eq!(agente.status("GET", "/exportar", Value::Null).await, 403);

    for (cabecalho, credencial, completo) in [
        (header::COOKIE, beto.cookie.as_ref().unwrap().clone(), false),
        (header::AUTHORIZATION, format!("Bearer {}", le.token), false),
        (header::COOKIE, local.cookie.as_ref().unwrap().clone(), true),
    ] {
        let pedido = Request::get("/api/exportar")
            .header(cabecalho, credencial)
            .body(Body::empty())
            .unwrap();
        let resposta = a.app.clone().oneshot(pedido).await.unwrap();
        assert_eq!(resposta.status(), 200);
        assert_eq!(resposta.headers()[header::CONTENT_TYPE], "application/zip");
        let dados = axum::body::to_bytes(resposta.into_body(), 1 << 22)
            .await
            .unwrap();
        assert!(dados.starts_with(b"PK\x03\x04"));
        // O ZIP é sem compressão, então nomes e corpos podem ser procurados diretamente.
        let texto = String::from_utf8_lossy(&dados).to_lowercase();
        assert!(texto.contains("corpo marcador aberto"));
        assert!(texto.contains("avisos.txt"));
        assert!(texto.contains("pulada (linha com cara de senha em claro)"));
        assert!(!texto.contains("senha: ver no cofre"));
        assert_eq!(
            texto
                .matches("pulada (linha com cara de senha em claro)")
                .count(),
            if completo { 2 } else { 1 }
        );
        assert!(!texto.contains("segredo-exportacao-42"));
        assert!(!texto.contains("{{secret:"));
        for isca in [
            "canal marcador oculto",
            "corpo marcador oculto",
            "titulo-marcador-oculto",
            "canal-marcador-oculto",
            "corpo marcador ia",
        ] {
            assert_eq!(texto.contains(isca), completo, "{isca}");
        }
    }
    let chefe = Cliente::ad(&a, "chefe").await;
    let eventos = chefe.get("/auditoria?acao=pacote.exportou_tudo").await;
    assert!(
        eventos["itens"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["detalhes"]["token_id"] == id_token)
    );
}
