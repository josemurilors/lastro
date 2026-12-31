//! Aceite de docs/registros.md pela API (itens 1 a 5; o 6 é do testes/telas.sh).

use std::time::{Duration, Instant};

use super::*;

/// Conta local com o poder `auditoria` e nada mais.
async fn auditor(a: &Ambiente) -> Cliente {
    conta_comum(a, "audita").await;
    for sql in [
        "INSERT INTO papeis (nome, poderes) VALUES ('Auditor', '{auditoria}')",
        "INSERT INTO atribuicoes (papel_id, usuario_id)
         SELECT p.id, u.id FROM papeis p, usuarios u WHERE p.nome = 'Auditor' AND u.login = 'audita'",
    ] {
        sqlx::query(sql).execute(&a.raiz).await.unwrap();
    }
    Cliente::entrar(a, "/sessao/local", "audita", SENHA_LOCAL)
        .await
        .unwrap()
}

async fn emergencia(a: &Ambiente) -> Cliente {
    let c = Cliente::local(a).await;
    assert_eq!(c.confirmar(SENHA_LOCAL).await, 204);
    c
}

/// Um canal aberto (o 1) e um oculto, cada um com documento e senha revelada.
async fn dois_canais(e: &Cliente) -> (i64, Vec<String>) {
    let corpo = json!({ "nome": "Escondido", "grupo_leitura": "rede" });
    let grupo = criar(e, "/categorias", corpo).await;
    let corpo = json!({ "categoria_id": grupo, "nome": "oculto", "grupo_leitura": null });
    let canal = criar(e, "/canais", corpo).await;
    let mut segredos = Vec::new();
    for (em, titulo) in [(1, "=aberto"), (canal, "isca escondida")] {
        let corpo = json!({ "tipo": "doc", "canal_id": em, "titulo": titulo,
            "conteudo": format!("Senha: ||Valor-do-canal-{em}-zz||"), "grupo_segredo": "equipe" });
        let (status, v, _) = e.pedir("POST", "/documentos", Some(corpo)).await;
        assert_eq!(status, 201, "{v}");
        let segredo = v["segredos"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(e.revelar(&segredo).await.0, 200);
        segredos.push(segredo);
    }
    (canal, segredos)
}

async fn csv(c: &Cliente, filtro: Value) -> String {
    let (status, v, _) = c.pedir("POST", "/auditoria/csv", Some(filtro)).await;
    assert_eq!(status, 200, "{v}");
    v["csv"].as_str().unwrap().to_string()
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn sem_o_poder_nada() {
    let a = ambiente().await;
    let ana = Cliente::ad(&a, "ana").await;
    for (metodo, rota) in [
        ("GET", "/auditoria"),
        ("GET", "/auditoria/pessoas"),
        ("GET", "/auditoria/sistema"),
        ("GET", "/auditoria/integridade"),
        ("POST", "/auditoria/csv"),
    ] {
        let corpo = (metodo == "POST").then(|| json!({}));
        assert_eq!(ana.pedir(metodo, rota, corpo).await.0, 403, "{rota}");
    }
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn canal_oculto_fora_da_lista_dos_filtros_do_csv_e_da_paginacao() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (_, segredos) = dois_canais(&e).await;
    let c = auditor(&a).await;
    let escondido = ["isca", "oculto", "Escondido", segredos[1].as_str()];
    let limpo = |v: &str| escondido.iter().all(|x| !v.contains(x));
    for tipo in [
        "",
        "documentos",
        "senhas",
        "permissoes",
        "barrados",
        "entradas",
        "pacotes",
    ] {
        let v = c
            .get(&format!("/auditoria?limite=200&tipo={tipo}"))
            .await
            .to_string();
        assert!(limpo(&v), "{tipo}: {v}");
    }
    let visto = csv(&c, json!({})).await;
    assert!(limpo(&visto), "{visto}");
    assert!(visto.contains("aberto"), "{visto}");
    // A emergência vê os dois; a página de quem não vê vem cheia só com o que é dele.
    let todos = e.get("/auditoria?limite=200&tipo=senhas").await.to_string();
    assert!(todos.contains(&segredos[1]), "{todos}");
    let v = c.get("/auditoria?limite=2&tipo=senhas").await;
    assert_eq!(v["itens"].as_array().unwrap().len(), 2, "{v}");
    assert!(limpo(&v.to_string()), "{v}");
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn frase_filtros_csv_e_o_proprio_download() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (_, segredos) = dois_canais(&e).await;
    let v = e.get("/auditoria?tipo=senhas").await;
    let revelou = v["itens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| {
            i["acao"] == "segredo.revelado" && i["objeto"] == format!("segredo:{}", segredos[0])
        })
        .unwrap();
    assert_eq!(revelou["frase"], "revelou a senha");
    assert!(revelou["alvo"]["texto"].is_string() && revelou["alvo"]["link"] == "/segredos");
    let quem: i64 = sqlx::query_scalar("SELECT id FROM usuarios WHERE emergencia")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    let v = e.get(&format!("/auditoria?pessoa={quem}&limite=200")).await;
    let itens = v["itens"].as_array().unwrap();
    assert!(
        !itens.is_empty() && itens.iter().all(|i| i["ator"]["login"] == "local"),
        "{v}"
    );
    let v = e.get("/auditoria?ate=2000-01-01T00:00:00Z").await;
    assert_eq!(v["itens"], json!([]));
    assert_eq!(e.pedir("GET", "/auditoria?de=ontem", None).await.0, 422);
    // Célula que a planilha executaria sai neutralizada; nenhuma senha aparece.
    let texto = csv(&e, json!({ "tipo": "documentos" })).await;
    assert!(texto.contains("\"'=aberto\""), "{texto}");
    let tudo = csv(&e, json!({})).await + &e.get("/auditoria?limite=200").await.to_string();
    assert!(!tudo.contains("Valor-do-canal"), "{tudo}");
    let v = e.get("/auditoria?limite=1").await;
    assert_eq!(v["itens"][0]["acao"], "registros.baixados");
    let sistema = e.get("/auditoria/sistema").await;
    assert_eq!(sistema["cofre"], true, "{sistema}");
    assert_eq!(sistema["copia"], Value::Null);
    assert_eq!(
        e.get("/auditoria/integridade").await["quebrada_em"],
        Value::Null
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn falha_de_entrada_guarda_a_origem() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    assert!(
        Cliente::entrar(&a, "/sessao/local", "ninguem", "x")
            .await
            .is_err()
    );
    let v = e.get("/auditoria?acao=sessao.falhou").await;
    assert!(v["itens"][0]["detalhes"]["origem"].is_string(), "{v}");
    assert!(!v.to_string().contains("ninguem"), "{v}");
}

/// Toda ação que o código grava tem frase.
#[test]
fn toda_acao_tem_frase() {
    let raiz = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut fontes = vec![raiz.join("infra/copia.sh")];
    for pasta in ["migrations", "crates/api/src"] {
        for f in std::fs::read_dir(raiz.join(pasta)).unwrap() {
            fontes.push(f.unwrap().path());
        }
    }
    let palavra = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    let mut acoes = std::collections::BTreeSet::new();
    for f in fontes {
        if f.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("testes")
        {
            continue;
        }
        let texto = std::fs::read_to_string(&f).unwrap();
        for aspa in ['"', '\''] {
            for trecho in texto.split(aspa) {
                if trecho == "lastro.ator" {
                    continue;
                }
                let Some((a, b)) = trecho.split_once('.') else {
                    continue;
                };
                let arquivo = [
                    "json",
                    "sh",
                    "html",
                    "txt",
                    "snap",
                    "dump",
                    "sql",
                    "rs", // caminhos de módulos Rust
                    "md",
                    "env",
                    "lock",
                    "localhost", // LASTRO_HOST padrão
                ];
                if palavra(a) && palavra(b) && !arquivo.contains(&b) {
                    acoes.insert(trecho.to_string());
                }
            }
        }
    }
    assert!(
        acoes.contains("segredo.revelado") && acoes.contains("copia.feita"),
        "{acoes:?}"
    );
    let sem: Vec<_> = acoes
        .iter()
        .filter(|a| crate::registros::frase(a).is_none())
        .collect();
    assert!(sem.is_empty(), "ação sem frase em registros.rs: {sem:?}");
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn cem_mil_eventos_em_ate_300_ms() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let c = auditor(&a).await;
    let quem: i64 = sqlx::query_scalar("SELECT id FROM usuarios WHERE emergencia")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    sqlx::query(
        "SELECT auditar($1, (ARRAY['sessao.entrou','documento.criado','canal.criado'])[1 + n % 3],
                (ARRAY['usuario:' || $1, 'documento:999999', 'canal:1'])[1 + n % 3])
         FROM generate_series(1, 100000) n",
    )
    .bind(quem)
    .execute(&a.raiz)
    .await
    .unwrap();
    for filtro in [
        String::new(),
        "tipo=pacotes".into(),
        "tipo=senhas".into(),
        "tipo=documentos".into(),
        format!("pessoa={}", quem + 999),
        "ate=2000-01-01T00:00:00Z".into(),
        "de=2000-01-01T00:00:00Z".into(),
    ] {
        for quem in [&c, &e] {
            let antes = Instant::now();
            quem.get(&format!("/auditoria?{filtro}")).await;
            let levou = antes.elapsed();
            assert!(levou < Duration::from_millis(300), "{filtro}: {levou:?}");
        }
    }
}
