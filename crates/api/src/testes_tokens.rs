//! docs/identidade.md, entrega 2: tokens, identidades de IA, as duas chaves e sessões.

use super::*;

struct Portador {
    app: Router,
    token: String,
}

impl Portador {
    async fn pedir(&self, metodo: &str, rota: &str, corpo: Value) -> (StatusCode, Value) {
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

    async fn status(&self, metodo: &str, rota: &str, corpo: Value) -> u16 {
        self.pedir(metodo, rota, corpo).await.0.as_u16()
    }
}

async fn token(a: &Ambiente, quem: &Cliente, corpo: Value) -> (i64, Portador) {
    let (status, v, _) = quem.pedir("POST", "/tokens", Some(corpo)).await;
    assert_eq!(status, 201, "{v}");
    let t = Portador {
        app: a.app.clone(),
        token: v["token"].as_str().unwrap().to_string(),
    };
    (v["id"].as_i64().unwrap(), t)
}

fn programa(escopos: &[&str]) -> Value {
    json!({ "nome": "script", "quem": "programa", "escopos": escopos })
}

fn pagina(canal: i64, titulo: &str) -> Value {
    json!({ "tipo": "doc", "canal_id": canal, "titulo": titulo, "conteudo": "texto" })
}

async fn confirmado(a: &Ambiente) -> Cliente {
    let c = Cliente::local(a).await;
    assert_eq!(c.confirmar(SENHA_LOCAL).await, 204);
    c
}

async fn chaves(admin: &Cliente, le_humanos: bool, escreve: bool, canais: &[i64]) -> StatusCode {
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
        "SELECT count(*) FROM auditoria WHERE acao = 'token.escrita' AND detalhes ->> 'token' = 'script'",
    )
    .fetch_one(&a.raiz)
    .await
    .unwrap();
    assert!(usos >= 2);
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
            // Rotas sem sessão não olham o token.
            if [
                "/config",
                "/primeiro-acesso",
                "/sessao/aberta",
                "/sessao/local",
            ]
            .contains(&rota.as_str())
                || (rota == "/sessao" && *metodo == "post")
            {
                continue;
            }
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
