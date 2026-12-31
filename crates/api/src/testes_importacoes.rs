//! Importar livros pela tela (docs/importar-livros.md, aceite 1, 3, 6 a 9), com o conversor
//! simulado: o "arquivo" enviado é a resposta que ele dá. O de verdade está em testes/conversor.sh.

use std::time::Duration;

use axum::{
    body::Bytes,
    routing::{get, post},
};

use super::{tokens::token, *};

async fn simulado() -> String {
    let converter = post(async |corpo: Bytes| {
        let texto = String::from_utf8_lossy(&corpo).into_owned();
        if texto.starts_with("TRAVA") {
            std::future::pending::<()>().await;
        }
        match texto.strip_prefix("ERRO ") {
            Some(erro) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({ "erro": erro }).to_string(),
            ),
            None => (StatusCode::OK, texto),
        }
    });
    let rotas = Router::new()
        .route(
            "/",
            converter.layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route("/healthz", get(async || "ok"));
    let porta = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", porta.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(porta, rotas).await.unwrap() });
    url
}

async fn com_conversor() -> Ambiente {
    let url = simulado().await;
    ambiente_sob(None, |c| c.conversor = url).await
}

fn livro(capitulos: &[(&str, &str)]) -> String {
    let capitulos: Vec<Value> = capitulos
        .iter()
        .map(|(titulo, texto)| {
            json!({ "titulo": titulo, "texto": texto, "descricao": "resumo", "avisos": [] })
        })
        .collect();
    json!({ "titulo": "Redes", "autor": "Ana Autora", "capitulos": capitulos, "avisos": [] })
        .to_string()
}

async fn enviar(quem: &Cliente, arquivo: &str, origem: Option<&str>) -> (StatusCode, Value) {
    let mut p = Request::post("/api/importacoes?nome=redes.pdf")
        .header(header::CONTENT_LENGTH, arquivo.len())
        .header(header::HOST, "lastro.localhost");
    if let Some(c) = &quem.cookie {
        p = p.header(header::COOKIE, c);
    }
    if let Some(c) = &quem.csrf {
        p = p.header("x-csrf", c);
    }
    if let Some(o) = origem {
        p = p.header(header::ORIGIN, o);
    }
    let pedido = p.body(Body::from(arquivo.to_string())).unwrap();
    let r = quem.app.clone().oneshot(pedido).await.unwrap();
    let status = r.status();
    let bytes = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Envia e espera a conversão acabar.
async fn convertido(quem: &Cliente, arquivo: &str) -> (String, Value) {
    let (status, v) = enviar(quem, arquivo, None).await;
    assert_eq!(status, 202, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    for _ in 0..200 {
        let v = quem.get(&format!("/importacoes/{id}")).await;
        if v["estado"] != "convertendo" {
            return (id, v);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("a conversão não acabou");
}

async fn aplicar(quem: &Cliente, id: &str, corpo: Value) -> (StatusCode, Value) {
    let rota = format!("/importacoes/{id}/aplicar");
    let (status, v, _) = quem.pedir("POST", &rota, Some(corpo)).await;
    (status, v)
}

fn pedido(canal: &str, atualizar: bool, capitulos: Value) -> Value {
    json!({ "grupo": "Estante", "canal": canal, "atualizar": atualizar, "capitulos": capitulos })
}

async fn titulos(a: &Ambiente, canal: i64) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT titulo FROM documentos WHERE canal_id = $1 AND estado_revisao = 'nao_revisado'
         ORDER BY id",
    )
    .bind(canal)
    .fetch_all(&a.raiz)
    .await
    .unwrap()
}

async fn contar(a: &Ambiente) -> (i64, i64) {
    sqlx::query_as("SELECT (SELECT count(*) FROM canais), (SELECT count(*) FROM documentos)")
        .fetch_one(&a.raiz)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn livro_vira_canal_sem_senha_e_so_atualiza_o_mesmo_arquivo() {
    let a = com_conversor().await;
    let local = Cliente::local(&a).await;
    let arquivo = livro(&[
        (
            "Introdução",
            "Começo.\n\nO protocolo tartaruga usa a porta 4040.",
        ),
        ("Capítulo 1", "Corpo.\n\n## Portas\n\nLista das portas."),
        (
            "Capítulo 2",
            "Fim.\nSenha: Valor-isca-7731\nx ||Outra-isca-55|| y",
        ),
        ("Apêndice", "Resto."),
    ]);
    let (id, v) = convertido(&local, &arquivo).await;
    assert_eq!(v["estado"], "pronta", "{v}");
    let caps = &v["previa"]["capitulos"];
    assert_eq!(
        caps[1]["secoes"],
        json!([{ "secao": 1, "titulo": "Portas" }])
    );
    assert_eq!(caps[2]["retiradas"][0]["linha"], 2, "{v}");
    assert_eq!(caps[2]["retiradas"][1]["linha"], 3, "{v}");
    let guardado: String =
        sqlx::query_scalar("SELECT resultado::text FROM importacoes WHERE id = $1")
            .bind(&id)
            .fetch_one(&a.raiz)
            .await
            .unwrap();
    assert!(!v.to_string().contains("isca") && !guardado.contains("isca"));

    let tudo = json!([{ "origem": 0 }, { "origem": 1, "dividir": [{ "secao": 1 }] },
        { "origem": 2, "titulo": "Encerramento" }, { "origem": 3, "juntar": true }]);
    let (status, v) = aplicar(&local, &id, pedido("Redes", false, tudo.clone())).await;
    assert_eq!(status, 200, "{v}");
    let canal = v["canal_id"].as_i64().unwrap();
    let esperado = [
        "Sobre o livro · Redes",
        "Introdução · Redes",
        "Capítulo 1 · Redes",
        "Portas · Redes",
        "Encerramento · Redes",
    ];
    assert_eq!(titulos(&a, canal).await, esperado);
    let sobre: String = sqlx::query_scalar(
        "SELECT r.conteudo FROM revisoes r JOIN documentos d ON d.id = r.documento_id
         WHERE d.titulo = 'Sobre o livro · Redes'",
    )
    .fetch_one(&a.raiz)
    .await
    .unwrap();
    assert!(sobre.contains("Ana Autora") && sobre.contains("redes.pdf"));
    assert!(sobre.contains("[[Portas · Redes]]") && sobre.contains("SHA-256: "));
    let ligacoes: i64 = sqlx::query_scalar("SELECT count(destino_id) FROM links")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    assert_eq!(ligacoes, 4);
    let perguntas = json!({ "perguntas": ["protocolo tartaruga"] });
    let (_, achado, _) = local
        .pedir("POST", "/memoria/lembrar", Some(perguntas))
        .await;
    assert!(achado.to_string().contains("4040"), "{achado}");
    assert_eq!(
        local
            .pedir("GET", &format!("/importacoes/{id}"), None)
            .await
            .0,
        404
    );
    let registros = local.get("/auditoria?limite=200").await.to_string();
    assert!(
        registros.contains("importou um livro no canal"),
        "{registros}"
    );
    let auditoria: String = sqlx::query_scalar("SELECT json_agg(a)::text FROM auditoria a")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    assert!(!auditoria.contains("isca") && auditoria.contains("livro.importado"));

    // O mesmo arquivo de novo: recusa o nome, e atualizar não muda nada.
    let antes = contar(&a).await;
    let (id, v) = convertido(&local, &arquivo).await;
    assert_eq!(v["mesmo_arquivo"][0]["canal_id"], canal, "{v}");
    let (status, v) = aplicar(&local, &id, pedido("Redes", false, tudo.clone())).await;
    assert_eq!(
        (status, &v["pode_atualizar"]),
        (StatusCode::CONFLICT, &json!(true))
    );
    let (status, v) = aplicar(&local, &id, pedido("redes", true, tudo.clone())).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!((&v["novas"], contar(&a).await), (&json!(0), antes));

    // Outro livro de mesmo nome não se mistura, nem pedindo para atualizar.
    let (id, _) = convertido(&local, &livro(&[("Introdução", "Outro livro.")])).await;
    for atualizar in [false, true] {
        let um = json!([{ "origem": 0 }]);
        let (status, v) = aplicar(&local, &id, pedido("Redes", atualizar, um)).await;
        assert_eq!(
            (status, &v["pode_atualizar"]),
            (StatusCode::CONFLICT, &json!(false))
        );
    }
    assert_eq!(contar(&a).await, antes);
    let um = json!([{ "origem": 0 }]);
    let (status, v) = aplicar(&local, &id, pedido("Redes 2", false, um)).await;
    assert_eq!(status, 200, "{v}");

    // Capítulo editado no Lastro não é sobrescrito, e nada é gravado.
    let pagina: i64 =
        sqlx::query_scalar("SELECT id FROM documentos WHERE titulo = 'Introdução · Redes'")
            .fetch_one(&a.raiz)
            .await
            .unwrap();
    let edicao = json!({ "base_numero": 1, "titulo": "Introdução · Redes", "conteudo": "meu" });
    let rota = format!("/documentos/{pagina}/revisoes");
    assert_eq!(local.status("POST", &rota, edicao).await, 201);
    let (id, _) = convertido(&local, &arquivo).await;
    let (status, v) = aplicar(&local, &id, pedido("Redes", true, tudo)).await;
    assert_eq!(status, 409, "{v}");
    assert_eq!(v["conflitos"][0]["pagina"], "Introdução · Redes", "{v}");
    assert_eq!(
        local.get(&format!("/documentos/{pagina}")).await["conteudo"],
        "meu"
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn importacao_e_so_do_administrador_que_enviou() {
    let a = com_conversor().await;
    let local = Cliente::local(&a).await;
    assert_eq!(local.confirmar(SENHA_LOCAL).await, 204);
    let chefe = Cliente::ad(&a, "chefe").await;
    let beto = Cliente::ad(&a, "beto").await;
    let arquivo = livro(&[("Um", "texto")]);
    let (id, _) = convertido(&local, &arquivo).await;

    let corpo = pedido("Redes", false, json!([{ "origem": 0 }]));
    let rotas = [
        ("GET", format!("/importacoes/{id}"), Value::Null),
        ("DELETE", format!("/importacoes/{id}"), Value::Null),
        ("POST", format!("/importacoes/{id}/aplicar"), corpo),
    ];
    let admin = local.clone();
    let (_, pessoa) = token(
        &a,
        &admin,
        json!({ "nome": "script", "quem": "programa", "escopos": ["humanos:ler"] }),
    )
    .await;
    let (_, ia) = token(&a, &admin, json!({ "nome": "ajudante", "quem": "ia" })).await;
    for (metodo, rota, corpo) in &rotas {
        let outro = chefe.pedir(metodo, rota, Some(corpo.clone())).await.0;
        assert_eq!(outro, 404, "{metodo} {rota}");
        let comum = beto.pedir(metodo, rota, Some(corpo.clone())).await.0;
        assert_eq!(comum, 403, "{metodo} {rota}");
        for t in [&pessoa, &ia] {
            let (status, v) = t.pedir(metodo, rota, corpo.clone()).await;
            assert!(status.is_client_error(), "{metodo} {rota}: {status} {v}");
        }
    }
    for t in [&pessoa, &ia] {
        let (status, _) = t.pedir("POST", "/importacoes", Value::Null).await;
        assert!(status.is_client_error());
    }
    assert_eq!(enviar(&beto, &arquivo, None).await.0, 403);
    let sem_csrf = Cliente {
        csrf: None,
        ..chefe.clone()
    };
    assert_eq!(enviar(&sem_csrf, &arquivo, None).await.0, 403);
    let fora = Some("https://outro.exemplo");
    assert_eq!(enviar(&chefe, &arquivo, fora).await.0, 403);
    assert_eq!(local.get("/importacoes/atual").await["id"], id.as_str());
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn falha_no_meio_nao_deixa_canal_nem_pagina() {
    let a = com_conversor().await;
    let local = Cliente::local(&a).await;
    let (id, _) = convertido(&local, &livro(&[("Um", "texto"), ("Explode", "texto")])).await;
    for sql in [
        "CREATE FUNCTION explodir() RETURNS trigger LANGUAGE plpgsql AS
         $$ BEGIN IF NEW.titulo LIKE 'Explode%' THEN RAISE 'sabotagem'; END IF; RETURN NEW; END $$",
        "CREATE TRIGGER explodir BEFORE INSERT ON revisoes FOR EACH ROW EXECUTE FUNCTION explodir()",
    ] {
        sqlx::query(sql).execute(&a.raiz).await.unwrap();
    }
    let antes = contar(&a).await;
    let tudo = json!([{ "origem": 0 }, { "origem": 1 }]);
    let (status, _) = aplicar(&local, &id, pedido("Redes", false, tudo)).await;
    assert_eq!(status, 500);
    assert_eq!(contar(&a).await, antes);
    assert_eq!(
        local.get(&format!("/importacoes/{id}")).await["estado"],
        "pronta"
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn recusas_cancelamento_reinicio_e_limites() {
    let sem = ambiente().await;
    let local = Cliente::local(&sem).await;
    let (status, v) = enviar(&local, "x", None).await;
    assert_eq!(status, 503);
    assert!(v["erro"].as_str().unwrap().contains("--profile livros"));

    let a = com_conversor().await;
    let local = Cliente::local(&a).await;
    let grande = "a".repeat(1024 * 1024 + 1);
    assert_eq!(enviar(&local, &grande, None).await.0, 422);

    // Recusa do conversor, resposta fora de forma e erro com cara de senha.
    for (arquivo, erro) in [
        ("ERRO o PDF tem senha ou DRM", "o PDF tem senha ou DRM"),
        (
            "{\"isca\":1}",
            "a resposta do conversor veio fora do esperado",
        ),
        ("ERRO Senha: isca-123", "a conversão falhou"),
    ] {
        let (_, v) = convertido(&local, arquivo).await;
        assert_eq!((&v["estado"], &v["erro"]), (&json!("falhou"), &json!(erro)));
    }

    let (status, v) = enviar(&local, "TRAVA", None).await;
    assert_eq!(status, 202, "{v}");
    let id = v["id"].as_str().unwrap();
    let (status, v) = enviar(&local, "TRAVA", None).await;
    assert_eq!((status, &v["id"]), (StatusCode::CONFLICT, &json!(id)));
    let rota = format!("/importacoes/{id}");
    assert_eq!(local.pedir("DELETE", &rota, None).await.0, 204);
    assert_eq!(local.pedir("GET", &rota, None).await.0, 404);

    let (status, v) = enviar(&local, "TRAVA", None).await;
    assert_eq!(status, 202, "{v}");
    crate::importacoes::retomar(&a.estado).await.unwrap();
    let v = local.get("/importacoes/atual").await;
    assert_eq!(v["estado"], "falhou");
    assert!(v["erro"].as_str().unwrap().contains("reiniciou"));
    // Aqui o processo não reiniciou de fato: cancelar encerra a tarefa que sobrou.
    assert_eq!(
        local.pedir("DELETE", "/importacoes/atual", None).await.0,
        204
    );
    convertido(&local, "ERRO expira").await;

    sqlx::query("UPDATE importacoes SET criado_em = now() - interval '25 hours'")
        .execute(&a.raiz)
        .await
        .unwrap();
    crate::importacoes::limpar(&a.estado).await.unwrap();
    assert_eq!(local.pedir("GET", "/importacoes/atual", None).await.0, 404);

    sqlx::query(
        "INSERT INTO importacoes_envios (autor_id)
         SELECT id FROM usuarios, generate_series(1, 20) WHERE emergencia",
    )
    .execute(&a.raiz)
    .await
    .unwrap();
    assert_eq!(enviar(&local, &livro(&[("Um", "t")]), None).await.0, 429);
}

async fn contar_barrados(a: &Ambiente) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM auditoria WHERE acao = 'texto.barrado'")
        .fetch_one(&a.raiz)
        .await
        .unwrap()
}

/// Tudo o que a importação deixou escrito: prévia, páginas, descrições e auditoria.
async fn escrito(a: &Ambiente) -> String {
    sqlx::query_scalar(
        "SELECT concat(
           (SELECT string_agg(concat(arquivo, resultado::text, erro), '') FROM importacoes),
           (SELECT string_agg(concat(titulo, conteudo), '') FROM revisoes),
           (SELECT string_agg(descricao, '') FROM documentos),
           (SELECT string_agg(a::text, '') FROM auditoria a))",
    )
    .fetch_one(&a.raiz)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn o_escape_nao_esconde_senha_cadastrada_nem_a_cerca() {
    let a = com_conversor().await;
    let local = Cliente::local(&a).await;
    let senha = "Ab<9x&kLm2";
    local.segredo("equipe", senha).await;
    let chave = format!(
        "-----{} PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----",
        "BEGIN", // em partes: isca, não chave
        "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7VJTUt9Us8cKj"
    );
    let texto = format!(
        "antes\n{senha}\nx ||Outra-isca-55|| y\n{chave}\n```\nsenha: Isca-cerca-1\n```\n## {senha}\nfim"
    );
    let arquivo = json!({ "titulo": senha, "autor": senha, "avisos": [senha],
        "capitulos": [{ "titulo": senha, "descricao": senha, "texto": texto, "avisos": [senha] }] });
    let (id, v) = convertido(&local, &arquivo.to_string()).await;
    assert_eq!(v["estado"], "pronta", "{v}");
    let retiradas = v["previa"]["capitulos"][0]["retiradas"].to_string();
    assert!(!retiradas.contains("cadastrada"), "{retiradas}");
    assert_eq!(v["previa"]["capitulos"][0]["titulo"], "Capítulo 1");
    let (status, r) = aplicar(
        &local,
        &id,
        pedido("Redes", false, json!([{ "origem": 0 }])),
    )
    .await;
    assert_eq!(status, 200, "{r}");
    let tudo = format!("{v}{}", escrito(&a).await);
    for isca in ["9x", "kLm2", "isca-55", "MIIEvQ", "Isca-cerca"] {
        assert!(!tudo.contains(isca), "{isca}: {tudo}");
    }
    // Um palpite, por mais que a mesma senha se repita.
    assert_eq!(contar_barrados(&a).await, 1);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn importar_nao_serve_de_oraculo_de_senhas() {
    let a = com_conversor().await;
    let local = Cliente::local(&a).await;
    let senhas: Vec<String> = (1..=6).map(|i| format!("Senha-secreta-{i}")).collect();
    for s in &senhas {
        local.segredo("equipe", s).await;
    }
    let (id, _) = convertido(&local, &livro(&[("Um", "texto")])).await;
    let um = json!([{ "origem": 0 }]);
    let (status, v) = aplicar(&local, &id, pedido(&senhas[0], false, um.clone())).await;
    assert_eq!(
        (status, &v["campo"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("canal"))
    );
    let capitulos = json!([{ "origem": 0, "titulo": senhas[1] }]);
    let (status, v) = aplicar(&local, &id, pedido("Redes", false, capitulos)).await;
    assert_eq!(status, 422, "{v}");
    assert_eq!(v["barradas"][0]["motivo"], "linha com cara de senha");
    assert!(!v.to_string().contains("secreta"), "{v}");
    assert_eq!(contar_barrados(&a).await, 2);
    assert_eq!(
        local.pedir("DELETE", "/importacoes/atual", None).await.0,
        204
    );

    // Sobram três palpites: um arquivo com seis senhas não responde nenhuma.
    let texto = senhas.join("\n");
    let (id, v) = convertido(&local, &livro(&[("Um", &texto)])).await;
    assert_eq!(
        (&v["estado"], &v["erro"], &v["previa"]),
        (
            &json!("falhou"),
            &json!("muitas tentativas, aguarde"),
            &Value::Null
        )
    );
    assert_eq!(contar_barrados(&a).await, 5);
    assert_eq!(enviar(&local, &livro(&[("Um", "t")]), None).await.0, 429);
    let (status, _) = aplicar(&local, &id, pedido("Redes", false, um)).await;
    assert_eq!(status, 422);
    assert!(!escrito(&a).await.contains("secreta-"));
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn resposta_hostil_e_texto_remontado() {
    let a = com_conversor().await;
    let local = Cliente::local(&a).await;
    // Recuado é código; aparado, viraria HTML e ligação ativos.
    let avisos: Vec<String> = (0..300).map(|i| format!("aviso {i}")).collect();
    let capitulos: Vec<Value> = (0..12)
        .map(|i| {
            json!({ "titulo": format!("C{i}"), "descricao": "", "avisos": avisos,
                "texto": "    <img src=x>\n\n    [a](javascript:alert(1))" })
        })
        .collect();
    let arquivo =
        json!({ "titulo": null, "autor": null, "avisos": avisos, "capitulos": capitulos });
    let (id, v) = convertido(&local, &arquivo.to_string()).await;
    assert_eq!(v["estado"], "pronta", "{v}");
    let total: usize = v["previa"]["capitulos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["avisos"].as_array().unwrap().len())
        .chain([v["previa"]["avisos"].as_array().unwrap().len()])
        .sum();
    assert_eq!(total, 2000);
    let (status, r) = aplicar(
        &local,
        &id,
        pedido("Redes", false, json!([{ "origem": 0 }])),
    )
    .await;
    assert_eq!(status, 200, "{r}");
    let pagina: String =
        sqlx::query_scalar("SELECT conteudo FROM revisoes WHERE titulo = 'C0 · Redes'")
            .fetch_one(&a.raiz)
            .await
            .unwrap();
    assert!(pagina.starts_with("\\<img"), "{pagina}");

    // A limpeza encerra a tarefa que passou do tempo, e a vaga volta.
    assert_eq!(enviar(&local, "TRAVA", None).await.0, 202);
    sqlx::query("UPDATE importacoes SET criado_em = now() - interval '31 minutes'")
        .execute(&a.raiz)
        .await
        .unwrap();
    crate::importacoes::limpar(&a.estado).await.unwrap();
    assert_eq!(local.get("/importacoes/atual").await["estado"], "falhou");
    assert_eq!(enviar(&local, "TRAVA", None).await.0, 202);
}
