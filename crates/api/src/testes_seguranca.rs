//! Revisão de segurança de docs/permissoes.md: cada teste afirma o comportamento seguro. A
//! mensagem "FALHA …" diz o que aconteceria sem ele.

use std::time::Instant;

use super::*;
use std::io::{Read, Write};

async fn usuario(a: &Ambiente, login: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM usuarios WHERE login = $1")
        .bind(login)
        .fetch_one(&a.raiz)
        .await
        .unwrap()
}

async fn ad_parado(a: &Ambiente) {
    sqlx::query(
        "UPDATE usuarios SET conferido_em = now() - interval '61 minutes' WHERE tipo = 'pessoa'",
    )
    .execute(&a.raiz)
    .await
    .unwrap();
}

/// Instalação em que nenhuma equipe tem o papel de Administrador (subiu sem LDAP_GRUPO_ADMIN).
async fn sem_equipe_admin(a: &Ambiente) {
    for sql in [
        "DELETE FROM atribuicoes WHERE equipe_id IS NOT NULL",
        "DELETE FROM acessos WHERE equipe_id IN (SELECT id FROM equipes WHERE nome = 'Administradores')",
        "DELETE FROM equipe_ad WHERE equipe_id IN (SELECT id FROM equipes WHERE nome = 'Administradores')",
        "DELETE FROM equipes WHERE nome = 'Administradores'",
    ] {
        sqlx::query(sql).execute(&a.raiz).await.unwrap();
    }
}

async fn reiniciar(a: &Ambiente) {
    crate::permissoes::preparar_administradores(&a.estado)
        .await
        .unwrap();
}

async fn ve(c: &Cliente, texto: &str) -> bool {
    c.get("/canais").await.to_string().contains(texto)
}

async fn grupo(e: &Cliente, nome: &str, quem: Option<&str>) -> (i64, i64) {
    let g = criar(
        e,
        "/categorias",
        json!({ "nome": nome, "grupo_leitura": quem }),
    )
    .await;
    let corpo =
        json!({ "categoria_id": g, "nome": format!("canal de {nome}"), "grupo_leitura": null });
    (g, criar(e, "/canais", corpo).await)
}

async fn dar(e: &Cliente, grupo: i64, itens: Value) {
    let rota = format!("/categorias/{grupo}/acessos");
    gravar(e, "PUT", &rota, json!({ "itens": itens })).await;
}

async fn doc_em(e: &Cliente, canal: i64, conteudo: &str) -> i64 {
    let corpo =
        json!({ "tipo": "doc", "canal_id": canal, "titulo": conteudo, "conteudo": conteudo });
    criar(e, "/documentos", corpo).await
}

// ---- suspeita A ----

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn reinicio_nao_da_administrador_a_equipe_criada_por_delegado() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    sem_equipe_admin(&a).await;
    let (id, c) = conta(&a, &e, "delegado").await;
    papel(&e, "Pessoas", &["pessoas"], &[id], &[]).await;
    equipe(&c, "Administradores", &[id], &[id]).await;
    assert_eq!(poderes(&c).await, json!(["pessoas"]));
    reiniciar(&a).await;
    assert_eq!(
        poderes(&c).await,
        json!(["pessoas"]),
        "FALHA A1: o delegado virou Administrador no reinício"
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn reinicio_nao_devolve_papel_retirado() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let chefe = Cliente::ad(&a, "chefe").await;
    assert_eq!(chefe.pedir("GET", "/papeis", None).await.0, 200);
    assert_eq!(administradores(&e, &[], &[]).await.0, 204);
    assert_eq!(chefe.pedir("GET", "/papeis", None).await.0, 403);
    reiniciar(&a).await;
    assert_eq!(
        chefe.pedir("GET", "/papeis", None).await.0,
        403,
        "FALHA A2: o reinício devolveu o Administrador ao grupo do AD"
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn grupo_de_leitores_chamado_administradores_continua_so_leitor() {
    let a = ambiente().await;
    sem_equipe_admin(&a).await;
    // O que a 0006 cria para um canal restrito ao grupo do AD "Administradores" já confirmado;
    // aqui o grupo de leitores se chama "rede" no AD e "Administradores" na equipe.
    for sql in [
        "UPDATE equipes SET nome = 'Administradores' WHERE nome = 'rede'",
        "UPDATE equipe_ad SET nome = 'Administradores' WHERE nome = 'rede'",
    ] {
        sqlx::query(sql).execute(&a.raiz).await.unwrap();
    }
    let ana = Cliente::ad(&a, "ana").await;
    assert_eq!(ana.pedir("GET", "/papeis", None).await.0, 403);
    reiniciar(&a).await;
    assert_eq!(
        ana.pedir("GET", "/papeis", None).await.0,
        403,
        "FALHA A3: quem só lia um canal restrito virou Administrador"
    );
}

// ---- suspeita B e itens 3 ----

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn efeito_todo_invisivel_pede_confirmacao() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (resp, c) = conta(&a, &e, "resp").await;
    let (novo, c_novo) = conta(&a, &e, "novo").await;
    let time = equipe(&e, "Time", &[], &[resp]).await;
    grupo(&e, "Secreto", Some("Time")).await;
    assert!(!ve(&c, "Secreto").await);
    let corpo = json!({ "membros": [novo], "responsaveis": [resp] });
    let (status, v, _) = c
        .pedir("PUT", &format!("/equipes/{time}"), Some(corpo))
        .await;
    assert!(
        status == 409,
        "FALHA B1: {status} {v}; gravou sem aviso e novo vê Secreto = {}",
        ve(&c_novo, "Secreto").await
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn parte_oculta_que_muda_vence_a_previa() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (resp, c) = conta(&a, &e, "resp").await;
    let (novo, c_novo) = conta(&a, &e, "novo").await;
    let time = equipe(&e, "Time", &[], &[resp]).await;
    let (aberto, _) = grupo(&e, "Visivel", Some("Time")).await;
    dar(
        &e,
        aberto,
        json!([{ "equipe": time, "nivel": 2 }, { "usuario": resp, "nivel": 1 }]),
    )
    .await;
    let rota = format!("/equipes/{time}");
    let mut corpo = json!({ "membros": [novo], "responsaveis": [resp] });
    let (status, v, _) = c.pedir("PUT", &rota, Some(corpo.clone())).await;
    assert_eq!(status, 409, "{v}");
    corpo["previa"] = v["previa"]["previa"].clone();
    grupo(&e, "Secreto", Some("Time")).await;
    let (status, v, _) = c.pedir("PUT", &rota, Some(corpo)).await;
    assert!(
        status == 409,
        "FALHA B2: {status} {v}; o efeito cresceu depois da prévia e novo vê Secreto = {}",
        ve(&c_novo, "Secreto").await
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn incluir_pessoa_com_ad_parado_tem_previa() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let ana = Cliente::ad(&a, "ana").await;
    let id = usuario(&a, "ana").await;
    let (resp, _) = conta(&a, &e, "resp").await;
    let time = equipe(&e, "Time", &[], &[resp]).await;
    let segredo_de_time = e.segredo("Time", "Valor-do-time-991").await;
    ad_parado(&a).await;
    let corpo = json!({ "membros": [id], "responsaveis": [resp] });
    let (status, v, _) = e
        .pedir("PUT", &format!("/equipes/{time}"), Some(corpo))
        .await;
    crate::sincronia::sincronizar(&a.estado).await.unwrap();
    assert_eq!(ana.confirmar("senha-ana").await, 204);
    assert!(
        status == 409,
        "FALHA B3: {status} {v}; sem prévia, e depois da conferência ana revela = {}",
        ana.revelar(&segredo_de_time).await.0
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn mover_canal_para_grupo_aberto_tem_previa() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (_, canal) = grupo(&e, "Fechado", Some("rede")).await;
    doc_em(&e, canal, "isca-fechada").await;
    let beto = Cliente::ad(&a, "beto").await;
    let rota = format!("/canais/{canal}/informacoes");
    assert_eq!(beto.pedir("GET", &rota, None).await.0, 404);
    let corpo = json!({ "categoria_id": 1, "nome": "movido", "grupo_leitura": null });
    let (status, v, _) = e
        .pedir("PUT", &format!("/canais/{canal}"), Some(corpo))
        .await;
    assert!(
        status == 409,
        "FALHA C1: {status} {v}; sem prévia, beto lê = {}",
        beto.pedir("GET", &rota, None).await.0
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn abrir_quem_ve_tem_previa() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (g, _) = grupo(&e, "Fechado", Some("rede")).await;
    let corpo = json!({ "nome": "Fechado", "grupo_leitura": null });
    let (status, v, _) = e
        .pedir("PUT", &format!("/categorias/{g}"), Some(corpo))
        .await;
    assert!(
        status == 409,
        "FALHA C2: {status} {v}; grupo aberto a todos sem prévia"
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn mover_documento_para_canal_aberto_pede_confirmacao() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (_, canal) = grupo(&e, "Fechado", Some("rede")).await;
    let doc = doc_em(&e, canal, "isca-antiga").await;
    let corpo = json!({ "base_numero": 1, "titulo": "limpo", "conteudo": "limpo" });
    criar_revisao(&e, doc, corpo).await;
    let beto = Cliente::ad(&a, "beto").await;
    let antiga = format!("/documentos/{doc}/revisoes/1");
    assert_eq!(beto.pedir("GET", &antiga, None).await.0, 404);
    let rota = format!("/documentos/{doc}/canal");
    let (status, v, _) = e.pedir("PUT", &rota, Some(json!({ "canal_id": 1 }))).await;
    assert!(
        status == 409,
        "FALHA C3: {status} {v}; sem confirmação, beto lê a revisão antiga = {}",
        beto.pedir("GET", &antiga, None).await.0
    );
}

async fn criar_revisao(c: &Cliente, doc: i64, corpo: Value) {
    let (status, v, _) = c
        .pedir("POST", &format!("/documentos/{doc}/revisoes"), Some(corpo))
        .await;
    assert_eq!(status, 201, "{v}");
}

// ---- item 2 ----

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn delegado_nao_ocupa_o_nome_de_grupo_do_ad() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (id, c) = conta(&a, &e, "delegado").await;
    let (chefe, _) = conta(&a, &e, "chefia").await;
    papel(&e, "Pessoas", &["pessoas"], &[id], &[]).await;
    // A equipe legítima: chama-se "Suporte" e vem do grupo do AD "suporte-n2".
    let suporte = equipe(&e, "Suporte", &[], &[chefe]).await;
    let corpo = json!({ "membros": [], "responsaveis": [chefe], "grupos_ad": ["suporte-n2"] });
    gravar(&e, "PUT", &format!("/equipes/{suporte}"), corpo).await;
    let nova = json!({ "nome": "suporte-n2" });
    let (status, v, _) = c.pedir("POST", "/equipes", Some(nova)).await;
    assert_eq!(status, 422, "FALHA D1: ocupou o nome do grupo: {v}");
    grupo(&e, "Chamados", Some("suporte-n2")).await;
    assert!(
        !ve(&c, "Chamados").await,
        "FALHA D1: o quem vê 'suporte-n2' foi para a equipe do delegado"
    );
}

// ---- item 4 ----

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn responsavel_com_ad_parado_nao_muda_quem_revela() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let ana = Cliente::ad(&a, "ana").await;
    let (cumplice, _) = conta(&a, &e, "cumplice").await;
    assert_eq!(ana.confirmar("senha-ana").await, 204);
    let s = ana.segredo("rede", "Valor-da-rede-553").await;
    ad_parado(&a).await;
    assert_eq!(ana.revelar(&s).await.0, 404);
    let corpo = json!({ "usuarios": [cumplice], "equipes": [] });
    let (status, v) = aplicar(&ana, "PUT", &format!("/segredos/{s}/reveladores"), corpo).await;
    assert!(
        status != 204,
        "FALHA E1: {status} {v}; AD parado trocou a lista de quem revela"
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn senha_inicial_vencida_nao_vira_definitiva() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let v = gravar(
        &e,
        "POST",
        "/contas",
        json!({ "login": "tarde", "nome": "t" }),
    )
    .await;
    let inicial = v["senha_inicial"].as_str().unwrap();
    let c = Cliente::entrar(&a, "/sessao/local", "tarde", inicial)
        .await
        .unwrap();
    sqlx::query("UPDATE senhas_contas SET vence_em = now() - interval '1 hour'")
        .execute(&a.raiz)
        .await
        .unwrap();
    let troca = json!({ "atual": inicial, "nova": SENHA });
    let status = c.status("POST", "/sessao/senha", troca).await;
    assert!(
        status != 204,
        "FALHA E2: senha inicial vencida trocada ({status})"
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn gerenciar_dado_a_mao_nao_muda_acessos_com_ad_parado() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let ana = Cliente::ad(&a, "ana").await;
    let id = usuario(&a, "ana").await;
    let (cumplice, _) = conta(&a, &e, "cumplice").await;
    let (g, _) = grupo(&e, "Meu", None).await;
    dar(&e, g, json!([{ "usuario": id, "nivel": 3 }])).await;
    assert_eq!(ana.confirmar("senha-ana").await, 204);
    ad_parado(&a).await;
    let itens = json!([{ "usuario": id, "nivel": 3 }, { "usuario": cumplice, "nivel": 3 }]);
    let (status, v) = aplicar(
        &ana,
        "PUT",
        &format!("/categorias/{g}/acessos"),
        json!({ "itens": itens }),
    )
    .await;
    assert!(
        status != 204,
        "FALHA E3: {status} {v}; contrato só promete ler e escrever"
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn resiste_conta_desativada_perde_a_sessao_aberta() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (id, c) = conta(&a, &e, "sai").await;
    let rota = format!("/contas/{id}/ativa");
    assert_eq!(e.status("PUT", &rota, json!({ "ativa": false })).await, 204);
    assert_eq!(c.pedir("GET", "/canais", None).await.0, 401);
    assert_eq!(e.status("PUT", &rota, json!({ "ativa": true })).await, 204);
    assert_eq!(c.pedir("GET", "/canais", None).await.0, 401);
}

// ---- item 1 ----

// Nome repetido revelar canal ou grupo oculto é limite aceito: docs/permissoes.md, "Aceito como
// limite".

// ---- item 6 ----

/// Trava a linha, dispara o pedido (que já passou pela conferência de permissão e espera a
/// trava), faz `meio` e solta.
async fn durante<F: Future<Output = ()>>(
    a: &Ambiente,
    trava: &'static str,
    quem: &Cliente,
    metodo: &'static str,
    rota: String,
    corpo: Value,
    meio: impl FnOnce(sqlx::Transaction<'static, sqlx::Postgres>) -> F,
) -> (u16, Value) {
    let mut tx = a.raiz.begin().await.unwrap();
    sqlx::query(trava).execute(&mut *tx).await.unwrap();
    let quem = quem.clone();
    let pedido = tokio::spawn(async move {
        let (status, v, _) = quem.pedir(metodo, &rota, Some(corpo)).await;
        (status.as_u16(), v)
    });
    let inicio = Instant::now();
    loop {
        let esperando: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity
             WHERE datname = current_database() AND wait_event_type = 'Lock'",
        )
        .fetch_one(&a.raiz)
        .await
        .unwrap();
        if esperando > 0 {
            break;
        }
        assert!(
            !pedido.is_finished() && inicio.elapsed().as_secs() < 10,
            "não esperou a trava"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    meio(tx).await;
    pedido.await.unwrap()
}

/// Grupo aberto para escrita a `quem`, mais um documento e um canal fechado que ele não vê.
async fn cenario(a: &Ambiente, e: &Cliente) -> (i64, Cliente, i64, i64, i64) {
    let (id, c) = conta(a, e, "editor").await;
    let (g, canal) = grupo(e, "Obra", Some("rede")).await;
    dar(e, g, json!([{ "usuario": id, "nivel": 2 }])).await;
    let doc = doc_em(e, canal, "rascunho").await;
    let (_, fechado) = grupo(e, "Cofre", Some("rede")).await;
    (g, c, id, doc, fechado)
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn mover_confere_o_canal_em_que_o_documento_esta() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (_, c, _, doc, fechado) = cenario(&a, &e).await;
    let (status, v) = durante(
        &a,
        "SELECT 1 FROM documentos FOR UPDATE",
        &c,
        "PUT",
        format!("/documentos/{doc}/canal"),
        json!({ "canal_id": 1 }),
        async |mut tx| {
            // Outra pessoa move o documento para o canal fechado antes deste pedido gravar.
            sqlx::query("UPDATE documentos SET canal_id = $1 WHERE id = $2")
                .bind(fechado)
                .bind(doc)
                .execute(&mut *tx)
                .await
                .unwrap();
            tx.commit().await.unwrap();
        },
    )
    .await;
    let canal: i64 = sqlx::query_scalar("SELECT canal_id FROM documentos WHERE id = $1")
        .bind(doc)
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    assert!(
        canal == fechado,
        "FALHA G1: {status} {v}; tirou o documento de um canal que não vê (agora no {canal})"
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn edicao_nao_grava_depois_de_retirada_a_permissao() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (g, c, _, doc, _) = cenario(&a, &e).await;
    let (status, v) = durante(
        &a,
        "SELECT pg_advisory_xact_lock(hashtext('permissoes'))",
        &c,
        "POST",
        format!("/documentos/{doc}/revisoes"),
        json!({ "base_numero": 1, "titulo": "tarde", "conteudo": "gravado sem permissão" }),
        async |mut tx| {
            sqlx::query("DELETE FROM acessos WHERE categoria_id = $1")
                .bind(g)
                .execute(&mut *tx)
                .await
                .unwrap();
            tx.commit().await.unwrap();
        },
    )
    .await;
    assert_eq!(
        c.pedir("GET", &format!("/documentos/{doc}"), None).await.0,
        404
    );
    assert!(
        status != 201,
        "FALHA G2: {status} {v}; gravou depois de perder o acesso"
    );
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn troca_de_valor_nao_grava_depois_de_retirada_a_permissao() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (id, c) = conta(&a, &e, "editor").await;
    equipe(&e, "Time", &[id], &[id]).await;
    let s = e.segredo("Time", "Valor-original-1").await;
    assert_eq!(c.revelar(&s).await.0, 200);
    let emergencia_id = usuario(&a, "local").await;
    let (status, v) = durante(
        &a,
        "SELECT pg_advisory_xact_lock(hashtext('permissoes'))",
        &c,
        "PUT",
        format!("/segredos/{s}/valor"),
        json!({ "valor": "Valor-do-intruso-2" }),
        async |mut tx| {
            sqlx::query("DELETE FROM reveladores WHERE segredo_id = $1")
                .bind(&s)
                .execute(&mut *tx)
                .await
                .unwrap();
            sqlx::query(
                "INSERT INTO reveladores (segredo_id, equipe_id)
                 SELECT $1, id FROM equipes WHERE nome = 'equipe'",
            )
            .bind(&s)
            .execute(&mut *tx)
            .await
            .unwrap();
            tx.commit().await.unwrap();
        },
    )
    .await;
    assert_eq!(c.revelar(&s).await.0, 404, "emergência {emergencia_id}");
    assert!(
        status != 200,
        "FALHA G3: {status} {v}; trocou o valor depois de sair da lista"
    );
}

// ---- restos ----

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn troca_com_cofre_fora_nao_diz_que_trocou() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let ana = Cliente::ad(&a, "ana").await;
    let s = ana.segredo("rede", "Valor-original-77").await;
    let retrato = || async {
        sqlx::query_as::<_, (String, i64, i64)>(
            "SELECT trocado_em::text, alterado_por,
               (SELECT count(*) FROM auditoria WHERE acao = 'segredo.trocado')
             FROM segredos WHERE id = $1",
        )
        .bind(&s)
        .fetch_one(&a.raiz)
        .await
        .unwrap()
    };
    let antes = retrato().await;
    // Um cofre que responde que está de pé e falha na hora de gravar.
    let porta = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", porta.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut c in porta.incoming().flatten() {
            let mut pedido = [0u8; 4096];
            let n = c.read(&mut pedido).unwrap_or(0);
            // Está de pé e aceita a credencial; só a gravação do valor falha.
            let pedido = String::from_utf8_lossy(&pedido[..n]).into_owned();
            let (status, corpo) = if pedido.starts_with("GET /v1/sys/health") {
                ("200 OK", "")
            } else if pedido.starts_with("POST /v1/auth/approle/login") {
                (
                    "200 OK",
                    r#"{"auth":{"client_token":"t","lease_duration":600}}"#,
                )
            } else {
                ("500 Internal Server Error", "")
            };
            let resposta = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{corpo}",
                corpo.len()
            );
            c.write_all(resposta.as_bytes()).ok();
        }
    });
    let quebrado = com_cofre(&a, &url);
    let c = Cliente::local(&quebrado).await;
    let rota = format!("/segredos/{s}/valor");
    let (status, v, _) = c
        .pedir("PUT", &rota, Some(json!({ "valor": "Valor-novo-88" })))
        .await;
    assert_eq!(status, 503, "{v}");
    assert_eq!(retrato().await, antes, "o banco diz que trocou");
    // Com o cofre de volta, a troca grava e é auditada uma vez.
    assert_eq!(
        ana.status("PUT", &rota, json!({ "valor": "Valor-novo-88" }))
            .await,
        200
    );
    let depois = retrato().await;
    assert!(depois.0 != antes.0 && depois.2 == antes.2 + 1, "{depois:?}");
    drop(e);
}

async fn pacote_de_teste(a: &Ambiente) -> std::path::PathBuf {
    let banco: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    let pasta = std::env::temp_dir().join(format!("pacote-{}-{banco}", std::process::id()));
    std::fs::create_dir_all(pasta.join("notas")).unwrap();
    let manifesto = json!({ "formato": "lastro-pacote/1", "nome": "p1", "grupo": "Importado",
        "criado_em": "2026-01-01T00:00:00Z", "canais": [{ "pasta": "notas", "nome": "notas" }] });
    std::fs::write(pasta.join("pacote.json"), manifesto.to_string()).unwrap();
    escrever(&pasta, "texto um");
    pasta
}

fn escrever(pasta: &std::path::Path, texto: &str) {
    let nota = format!("---\ntitulo: Um\ntipo: doc\n---\n{texto}\n");
    std::fs::write(pasta.join("notas/um.md"), nota).unwrap();
}

async fn importar(a: &Ambiente, pasta: &std::path::Path) -> Result<(), String> {
    crate::pacote::importar(&a.estado, pasta, true, Some("todos"), "humano", false)
        .await
        .map_err(|e| e.to_string())
}

async fn esperar_trava(a: &Ambiente) {
    for _ in 0..500 {
        let n: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity
             WHERE datname = current_database() AND wait_event_type = 'Lock'",
        )
        .fetch_one(&a.raiz)
        .await
        .unwrap();
        if n > 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("não esperou a trava");
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn importacao_confere_a_conta_na_transacao_que_grava() {
    let a = ambiente().await;
    let _e = emergencia(&a).await;
    let pasta = pacote_de_teste(&a).await;
    importar(&a, &pasta).await.unwrap();
    // Só o cabeçalho muda: nenhuma revisão, então o gatilho de revisão não barra por acaso.
    let nota = "---\ntitulo: Um\ntipo: doc\nrevisar_em: 2027-01-01\n---\ntexto um\n";
    std::fs::write(pasta.join("notas/um.md"), nota).unwrap();
    let mut tx = a.raiz.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('permissoes'))")
        .execute(&mut *tx)
        .await
        .unwrap();
    let desativar = async {
        esperar_trava(&a).await;
        sqlx::query("UPDATE usuarios SET ativo = false, desativado_em = now() WHERE emergencia")
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    };
    let (feito, ()) = tokio::join!(importar(&a, &pasta), desativar);
    assert!(feito.is_err(), "importou com a conta desativada");
}

// ---- custo ----

/// Tempo da consulta de `fotografar`, com o JIT padrão do Postgres e sem ele.
async fn medir_jit(a: &Ambiente, rotulo: &str) {
    const FOTO: &str = "WITH p AS (SELECT id FROM usuarios WHERE ativo AND NOT emergencia)
        SELECT p.id, 'canal', c.canal_id::text, c.nivel::int FROM p, niveis_de_canal(p.id) c WHERE c.nivel > 0
        UNION ALL SELECT p.id, 'grupo', g.categoria_id::text, g.nivel::int FROM p, niveis_de_grupo(p.id) g WHERE g.nivel > 0
        UNION ALL SELECT p.id, 'poder', x, 1 FROM p, unnest(poderes_de(p.id)) x
        UNION ALL SELECT p.id, 'segredo', s, 1 FROM p, segredos_de(p.id) s";
    let mut c = a.raiz.acquire().await.unwrap();
    for jit in ["on", "off"] {
        sqlx::query(AssertSqlSafe(format!("SET jit = {jit}")))
            .execute(&mut *c)
            .await
            .unwrap();
        let plano: Vec<String> =
            sqlx::query_scalar(AssertSqlSafe(format!("EXPLAIN ANALYZE {FOTO}")))
                .fetch_all(&mut *c)
                .await
                .unwrap();
        let fim: Vec<&String> = plano
            .iter()
            .filter(|l| {
                l.contains("Execution Time") || l.contains("Total ") || l.contains("Functions")
            })
            .collect();
        println!("MEDIDA {rotulo} jit={jit}: {fim:?}");
    }
    sqlx::query("RESET jit").execute(&mut *c).await.unwrap();
}

#[tokio::test]
#[ignore = "medição: rode com --nocapture"]
async fn custo_200_pessoas_300_canais_2000_segredos() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    medir_jit(&a, "base pequena").await;
    for sql in [
        "INSERT INTO usuarios (login, nome, tipo) SELECT 'p'||n, 'p'||n, 'local' FROM generate_series(1,200) n",
        "INSERT INTO equipes (nome) SELECT 't'||n FROM generate_series(1,20) n",
        "INSERT INTO equipe_membros (equipe_id, usuario_id) SELECT q.id, u.id FROM equipes q
           JOIN usuarios u ON u.login LIKE 'p%' AND u.id % 20 = q.id % 20 WHERE q.nome ~ '^t[0-9]'",
        "INSERT INTO categorias (nome) SELECT 'g'||n FROM generate_series(1,30) n",
        "INSERT INTO acessos (categoria_id, todos, nivel) SELECT id, true, 2 FROM categorias WHERE nome ~ '^g[0-9]'",
        "INSERT INTO acessos (categoria_id, usuario_id, nivel) SELECT id,
           (SELECT id FROM usuarios WHERE login = 'p1'), 3 FROM categorias WHERE nome ~ '^g[0-9]'",
        "INSERT INTO canais (categoria_id, nome) SELECT g.id, 'c'||n FROM generate_series(1,300) n
           JOIN LATERAL (SELECT id FROM categorias WHERE nome = 'g'||(1 + n % 30)) g ON true",
        "INSERT INTO segredos (rotulo, tipo, caminho_cofre, grupo_leitura, criado_por, alterado_por, responsavel_id, canal_id)
           SELECT 's', 'senha', 'medida/'||n, 't1', u.id, u.id, u.id, c.id FROM generate_series(1,2000) n
           JOIN LATERAL (SELECT id FROM usuarios WHERE login = 'p1') u ON true
           JOIN LATERAL (SELECT id FROM canais WHERE nome = 'c'||(1 + n % 300)) c ON true",
        "INSERT INTO reveladores (segredo_id, equipe_id) SELECT s.id, q.id FROM segredos s
           JOIN equipes q ON q.nome = 't'||(1 + ('x'||substr(md5(s.id),1,6))::bit(24)::int % 20)",
        "ANALYZE",
    ] {
        sqlx::query(sql).execute(&a.raiz).await.unwrap();
    }
    medir_jit(&a, "200/300/2000").await;
    let p: i64 = usuario(&a, "p1").await;
    let mut conexao = a.estado.cfg.pool.acquire().await.unwrap();
    let t = Instant::now();
    for _ in 0..10 {
        crate::acesso::Visao::ler(&mut conexao, &crate::sessao::sessao_local(p))
            .await
            .unwrap();
    }
    println!(
        "MEDIDA Visao::ler (pessoa): {:?} por pedido",
        t.elapsed() / 10
    );
    let plano: Vec<String> = sqlx::query_scalar(AssertSqlSafe(format!(
        "EXPLAIN ANALYZE SELECT * FROM segredos_de({p})"
    )))
    .fetch_all(&a.raiz)
    .await
    .unwrap();
    println!("MEDIDA plano segredos_de:\n{}", plano.join("\n"));
    drop(conexao);
    let eu = crate::sessao::Autenticado {
        token: String::new(),
        sessao: crate::sessao::sessao_local(usuario(&a, "local").await),
    };
    let t = Instant::now();
    drop(crate::fila::Mudanca::abrir(&a.estado, &eu).await.unwrap());
    println!("MEDIDA Mudanca::abrir: {:?}", t.elapsed());
    for (nome, sql) in [
        (
            "canais",
            "SELECT count(*) FROM usuarios p, niveis_de_canal(p.id) c WHERE p.ativo AND NOT p.emergencia",
        ),
        (
            "grupos",
            "SELECT count(*) FROM usuarios p, niveis_de_grupo(p.id) c WHERE p.ativo AND NOT p.emergencia",
        ),
        (
            "poderes",
            "SELECT count(*) FROM usuarios p, unnest(poderes_de(p.id)) c WHERE p.ativo AND NOT p.emergencia",
        ),
        (
            "segredos",
            "SELECT count(*) FROM usuarios p, segredos_de(p.id) c WHERE p.ativo AND NOT p.emergencia",
        ),
    ] {
        let t = Instant::now();
        let linhas: i64 = sqlx::query_scalar(sql).fetch_one(&a.raiz).await.unwrap();
        println!(
            "MEDIDA fotografar/{nome}: {:?} ({linhas} linhas)",
            t.elapsed()
        );
    }
    let time: i64 = sqlx::query_scalar("SELECT id FROM equipes WHERE nome = 't1'")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    let rota = format!("/equipes/{time}");
    let mut corpo = json!({ "membros": [p], "responsaveis": [p] });
    let t = Instant::now();
    let (status, v, _) = e.pedir("PUT", &rota, Some(corpo.clone())).await;
    println!("MEDIDA prévia (2 fotografias): {:?} {status}", t.elapsed());
    corpo["previa"] = v["previa"]["previa"].clone();
    let t = Instant::now();
    let (status, ..) = e.pedir("PUT", &rota, Some(corpo)).await;
    println!(
        "MEDIDA gravação (2 fotografias): {:?} {status}",
        t.elapsed()
    );
}

// ---- segunda conferência: esperas cruzadas, registros e o que as correções abriram ----

async fn eventos_de_quem_revela(a: &Ambiente, do_sistema: bool) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM auditoria
         WHERE acao = 'segredo.novo_revelador' AND (ator_id IS NULL) = $1",
    )
    .bind(do_sistema)
    .fetch_one(&a.raiz)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn entrada_pela_sincronia_e_responsavel_novo_avisam() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (dono, c) = conta(&a, &e, "dono").await;
    let (resp, _) = conta(&a, &e, "resp").await;
    let (outro, _) = conta(&a, &e, "outro").await;
    let time = equipe(&e, "Time", &[dono], &[resp]).await;
    c.segredo("Time", "Valor-do-dono-5521").await;
    let rota = format!("/equipes/{time}");
    let corpo = json!({ "membros": [dono], "responsaveis": [resp, outro] });
    gravar(&e, "PUT", &rota, corpo).await;
    assert_eq!(
        eventos_de_quem_revela(&a, false).await,
        1,
        "responsável novo"
    );
    a.ad.conta("cris", &["equipe"]);
    Cliente::ad(&a, "cris").await;
    let corpo = json!({ "membros": [dono], "responsaveis": [resp, outro],
        "grupos_ad": ["diretoria"], "locais": ["CN=diretoria,OU=Grupos,DC=exemplo"] });
    a.ad.conta("bia", &["diretoria"]);
    gravar(&e, "PUT", &rota, corpo).await;
    assert_eq!(eventos_de_quem_revela(&a, true).await, 0);
    a.ad.mudar("cris", |p| p.grupos.push("diretoria".into()));
    crate::sincronia::sincronizar(&a.estado).await.unwrap();
    crate::sincronia::sincronizar(&a.estado).await.unwrap();
    assert_eq!(eventos_de_quem_revela(&a, true).await, 1, "uma vez só");
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn disputa_no_banco_repete_o_pedido_uma_vez() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let corpo = json!({ "tipo": "doc", "canal_id": 1, "titulo": "t", "conteudo": "c" });
    sqlx::raw_sql(
        "CREATE SEQUENCE vez; GRANT USAGE ON SEQUENCE vez TO lastro_app;
         CREATE FUNCTION disputar() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
           IF nextval('vez') <> 2 THEN RAISE EXCEPTION 'disputa' USING ERRCODE = '40001'; END IF;
           RETURN NEW; END $$;
         CREATE TRIGGER disputar BEFORE INSERT ON documentos
           FOR EACH ROW EXECUTE FUNCTION disputar()",
    )
    .execute(&a.raiz)
    .await
    .unwrap();
    // Primeira vez disputa, segunda passa.
    let (status, v, _) = e.pedir("POST", "/documentos", Some(corpo.clone())).await;
    assert_eq!(status, 201, "{v}");
    // Daqui em diante disputa sempre: uma repetição, e o erro sai.
    let (status, v, _) = e.pedir("POST", "/documentos", Some(corpo)).await;
    assert_eq!(status, 500, "{v}");
    let vezes: i64 = sqlx::query_scalar("SELECT last_value FROM vez")
        .fetch_one(&a.raiz)
        .await
        .unwrap();
    assert_eq!(vezes, 4);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn so_equipe_sem_uso_e_apagada_e_so_pelo_administrador() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (id, c) = conta(&a, &e, "delegado").await;
    papel(&e, "Pessoas", &["pessoas"], &[id], &[]).await;
    let solta = equipe(&c, "solta", &[id], &[id]).await;
    let usada = equipe(&c, "usada", &[id], &[id]).await;
    c.segredo("usada", "Valor-em-uso-7710").await;
    let rota = |t: i64| format!("/equipes/{t}");
    assert_eq!(c.pedir("DELETE", &rota(solta), None).await.0, 403);
    assert_eq!(e.pedir("DELETE", &rota(usada), None).await.0, 422);
    assert_eq!(e.pedir("DELETE", &rota(solta), None).await.0, 204);
    assert_eq!(e.pedir("DELETE", &rota(solta), None).await.0, 404);
    // Responsável que não é Administrador não renomeia.
    let corpo = json!({ "nome": "outra", "membros": [id], "responsaveis": [id] });
    assert_eq!(c.status("PUT", &rota(usada), corpo).await, 403);
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn senha_vai_para_a_equipe_escolhida_pelo_id() {
    let a = ambiente().await;
    let e = emergencia(&a).await;
    let (id, c) = conta(&a, &e, "dono").await;
    let time = equipe(&e, "Time", &[id], &[id]).await;
    let novo = json!({ "rotulo": "r", "tipo": "senha", "grupo_leitura": time, "valor": "Valor-por-id-9931" });
    let (status, v, _) = c.pedir("POST", "/segredos", Some(novo)).await;
    assert_eq!(status, 201, "{v}");
    let doc = json!({ "tipo": "doc", "canal_id": 1, "titulo": "t",
        "conteudo": "Senha: ||Valor-em-doc-9932||", "grupo_segredo": time });
    let (status, v, _) = c.pedir("POST", "/documentos", Some(doc)).await;
    assert_eq!(status, 201, "{v}");
    let reveladas: i64 =
        sqlx::query_scalar("SELECT count(*) FROM reveladores WHERE equipe_id = $1")
            .bind(time)
            .fetch_one(&a.raiz)
            .await
            .unwrap();
    assert_eq!(reveladas, 2);
    // A tela só oferece as equipes da própria pessoa.
    let outra = equipe(&e, "Outra", &[], &[]).await;
    let (_, v, _) = c.pedir("GET", "/equipes", None).await;
    let minha = |id| {
        v["itens"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["id"] == id)
            .unwrap()["minha"]
            .clone()
    };
    assert_eq!(
        (minha(time), minha(outra)),
        (json!(true), json!(false)),
        "{v}"
    );
}

mod conferencia {
    use std::time::{Duration, Instant};

    use super::*;

    async fn usuario(a: &Ambiente, login: &str) -> i64 {
        sqlx::query_scalar("SELECT id FROM usuarios WHERE login = $1")
            .bind(login)
            .fetch_one(&a.raiz)
            .await
            .unwrap()
    }

    async fn sql(a: &Ambiente, s: &'static str) {
        sqlx::raw_sql(s).execute(&a.raiz).await.unwrap();
    }

    async fn ad_parado(a: &Ambiente) {
        sql(a, "UPDATE usuarios SET conferido_em = now() - interval '61 minutes' WHERE tipo = 'pessoa'").await;
    }

    /// Grupo restrito ou aberto com um canal. Devolve (grupo, canal).
    async fn grupo(e: &Cliente, nome: &str, quem: Option<&str>) -> (i64, i64) {
        let g = criar(
            e,
            "/categorias",
            json!({ "nome": nome, "grupo_leitura": quem }),
        )
        .await;
        let corpo =
            json!({ "categoria_id": g, "nome": format!("canal de {nome}"), "grupo_leitura": null });
        (g, criar(e, "/canais", corpo).await)
    }

    async fn dar(e: &Cliente, grupo: i64, itens: Value) {
        let rota = format!("/categorias/{grupo}/acessos");
        gravar(e, "PUT", &rota, json!({ "itens": itens })).await;
    }

    async fn doc_em(e: &Cliente, canal: i64, texto: &str) -> i64 {
        let corpo = json!({ "tipo": "doc", "canal_id": canal, "titulo": texto, "conteudo": texto });
        criar(e, "/documentos", corpo).await
    }

    async fn pedir(c: &Cliente, metodo: &str, rota: &str, corpo: Value) -> (u16, Value) {
        let (status, v, _) = c.pedir(metodo, rota, Some(corpo)).await;
        (status.as_u16(), v)
    }

    /// Trava com `trava` numa transação à parte, dispara o pedido, espera ele parar, roda `meio`.
    async fn durante<F: Future<Output = ()>>(
        a: &Ambiente,
        trava: &'static str,
        quem: &Cliente,
        metodo: &'static str,
        rota: String,
        corpo: Value,
        meio: impl FnOnce(sqlx::Transaction<'static, sqlx::Postgres>) -> F,
    ) -> (u16, Value) {
        let mut tx = a.raiz.begin().await.unwrap();
        sqlx::raw_sql(trava).execute(&mut *tx).await.unwrap();
        let quem = quem.clone();
        let pedido = tokio::spawn(async move { pedir(&quem, metodo, &rota, corpo).await });
        esperar(a, "Lock", &pedido).await;
        meio(tx).await;
        pedido.await.unwrap()
    }

    async fn esperar<T>(a: &Ambiente, tipo: &str, pedido: &tokio::task::JoinHandle<T>) {
        let inicio = Instant::now();
        loop {
            let n: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database()
                 AND (wait_event_type = $1 OR wait_event = $1)",
            )
            .bind(tipo)
            .fetch_one(&a.raiz)
            .await
            .unwrap();
            if n > 0 {
                return;
            }
            assert!(
                !pedido.is_finished() && inicio.elapsed().as_secs() < 10,
                "não parou em {tipo}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    // ---- A, por outro caminho: instalação sem a variável, delegado ocupa os dois nomes ----

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn delegado_que_ocupa_os_nomes_antes_do_reinicio_nao_vira_administrador() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        sql(&a, "SET session_replication_role = replica;
            DELETE FROM auditoria WHERE acao = 'equipe.administradores';
            DELETE FROM atribuicoes WHERE equipe_id IS NOT NULL;
            DELETE FROM acessos WHERE equipe_id IN (SELECT id FROM equipes WHERE nome = 'Administradores');
            DELETE FROM equipe_ad WHERE equipe_id IN (SELECT id FROM equipes WHERE nome = 'Administradores');
            DELETE FROM equipes WHERE nome = 'Administradores';
            SET session_replication_role = DEFAULT").await;
        let (id, c) = conta(&a, &e, "delegado").await;
        papel(&e, "Pessoas", &["pessoas"], &[id], &[]).await;
        equipe(&c, "ADMINISTRADORES", &[id], &[id]).await;
        equipe(&c, "Administradores 2", &[id], &[id]).await;
        equipe(&c, "equipe-admin", &[id], &[id]).await;
        for _ in 0..3 {
            crate::permissoes::preparar_administradores(&a.estado)
                .await
                .unwrap();
        }
        assert_eq!(poderes(&c).await, json!(["pessoas"]));
    }

    // ---- B, por outro caminho: quem revela, num canal que o Administrador não vê ----

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn efeito_oculto_em_quem_revela_pede_previa_de_novo_se_mudar() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let (adm, c) = conta(&a, &e, "adm").await;
        let (um, _) = conta(&a, &e, "um").await;
        let (dois, _) = conta(&a, &e, "dois").await;
        assert_eq!(administradores(&e, &[adm], &[]).await.0, 204);
        let (g, canal) = grupo(&e, "Oculto", Some("rede")).await;
        dar(&e, g, json!([{ "usuario": um, "nivel": 1 }])).await;
        let corpo = json!({ "tipo": "doc", "canal_id": canal, "titulo": "t",
            "conteudo": "Senha: ||Valor-oculto-4471||", "grupo_segredo": "equipe" });
        let (status, v) = pedir(&e, "POST", "/documentos", corpo).await;
        assert_eq!(status, 201, "{v}");
        let rota = format!(
            "/segredos/{}/reveladores",
            v["segredos"][0]["id"].as_str().unwrap()
        );
        let mut corpo =
            json!({ "usuarios": [um, dois], "equipes": [], "motivo": "troca de turno" });
        let (status, v) = pedir(&c, "PUT", &rota, corpo.clone()).await;
        assert_eq!(status, 409, "{v}");
        assert_eq!(v["previa"]["ocultos"], true, "{v}");
        assert!(!v.to_string().contains("\"segredo\""), "{v}");
        // O efeito oculto muda entre a prévia e a confirmação.
        corpo["previa"] = v["previa"]["previa"].clone();
        dar(
            &e,
            g,
            json!([{ "usuario": um, "nivel": 1 }, { "usuario": dois, "nivel": 1 }]),
        )
        .await;
        let (status, v) = pedir(&c, "PUT", &rota, corpo).await;
        assert_eq!(status, 409, "{v}");
    }

    // ---- C: por lista de acesso ----

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn lista_de_acesso_para_pessoa_com_ad_parado_pede_previa() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        Cliente::ad(&a, "ana").await;
        let ana = usuario(&a, "ana").await;
        let (g, _) = grupo(&e, "Fechado", Some("outros")).await;
        ad_parado(&a).await;
        let rota = format!("/categorias/{g}/acessos");
        let (status, v) = pedir(
            &e,
            "PUT",
            &rota,
            json!({ "itens": [{ "usuario": ana, "nivel": 1 }] }),
        )
        .await;
        assert_eq!(status, 409, "{v}");
    }

    // ---- D: aberturas que não passam por mover canal nem "quem vê" ----

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn vinculo_novo_do_ad_sempre_pede_previa() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let (resp, _) = conta(&a, &e, "resp").await;
        let time = equipe(&e, "Time", &[], &[resp]).await;
        grupo(&e, "Fechado", Some("Time")).await;
        // Ninguém desse grupo entrou ainda: "diretoria" é novo para o banco.
        a.ad.conta("nova", &["equipe", "diretoria"]);
        let corpo = json!({ "membros": [], "responsaveis": [resp], "grupos_ad": ["diretoria"],
            "locais": ["CN=diretoria,OU=Grupos,DC=exemplo"] });
        let (status, v) = pedir(&e, "PUT", &format!("/equipes/{time}"), corpo).await;
        let nova = Cliente::ad(&a, "nova").await;
        let ve = nova.get("/canais").await.to_string().contains("Fechado");
        assert!(
            status == 409,
            "FALHA N1: {status} {v}; vínculo gravado sem prévia; quem entra depois vê = {ve}"
        );
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn vinculo_novo_do_ad_avisa_o_responsavel_pela_senha() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let (dono, c) = conta(&a, &e, "dono").await;
        let (resp, _) = conta(&a, &e, "resp").await;
        let time = equipe(&e, "Time", &[dono], &[resp]).await;
        let segredo = c.segredo("Time", "Valor-do-dono-8812").await;
        Cliente::ad(&a, "ana").await;
        let corpo = json!({ "membros": [dono], "responsaveis": [resp], "grupos_ad": ["rede"],
            "locais": ["CN=rede,OU=Grupos,DC=exemplo"] });
        // "rede" já é de outra equipe no ambiente: troca o vínculo para não esbarrar no nome.
        sql(
            &a,
            "UPDATE equipes SET nome = 'antiga-rede' WHERE nome = 'rede';
                 UPDATE equipe_ad SET nome = 'antiga-rede' WHERE nome = 'rede'",
        )
        .await;
        gravar(&e, "PUT", &format!("/equipes/{time}"), corpo).await;
        let ana = Cliente::ad(&a, "ana").await;
        assert_eq!(ana.confirmar("senha-ana").await, 204);
        assert_eq!(ana.revelar(&segredo).await.0, 200, "ana passa a revelar");
        let avisos = c.get("/avisos").await;
        assert!(
            avisos["itens"] != json!([]),
            "FALHA N2: gente nova revela e o responsável não é avisado: {avisos}"
        );
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn mover_documento_entre_espacos_pede_previa() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let g = criar(
            &e,
            "/categorias",
            json!({ "nome": "Robo", "espaco": "ia", "grupo_leitura": null }),
        )
        .await;
        let canal = criar(
            &e,
            "/canais",
            json!({ "categoria_id": g, "nome": "r", "grupo_leitura": null }),
        )
        .await;
        let doc = doc_em(&e, canal, "rascunho-da-ia").await;
        let (status, v) = pedir(
            &e,
            "PUT",
            &format!("/documentos/{doc}/canal"),
            json!({ "canal_id": 1 }),
        )
        .await;
        assert_eq!(status, 409, "{v}");
    }

    // ---- F: o nome do grupo do AD ----

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn administrador_renomeia_equipe_que_ocupa_o_nome_do_grupo() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let (id, c) = conta(&a, &e, "delegado").await;
        let (chefe, _) = conta(&a, &e, "chefia").await;
        papel(&e, "Pessoas", &["pessoas"], &[id], &[]).await;
        let suporte = equipe(&e, "Suporte", &[], &[chefe]).await;
        let ocupada = equipe(&c, "suporte-n2", &[id], &[id]).await;
        // Não há rota que renomeie nem apague equipe.
        let corpo = json!({ "nome": "outro", "membros": [], "responsaveis": [chefe] });
        gravar(&e, "PUT", &format!("/equipes/{ocupada}"), corpo).await;
        let corpo = json!({ "membros": [], "responsaveis": [chefe], "grupos_ad": ["suporte-n2"] });
        let (status, v) = aplicar(&e, "PUT", &format!("/equipes/{suporte}"), corpo).await;
        assert!(
            status == 204,
            "FALHA F: {status} {v}; o Administrador não consegue vincular o grupo"
        );
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn quem_ve_na_criacao_nao_vai_para_a_equipe_do_delegado_sem_previa() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let (id, c) = conta(&a, &e, "delegado").await;
        papel(&e, "Pessoas", &["pessoas"], &[id], &[]).await;
        equipe(&c, "financeiro", &[id], &[id]).await;
        let corpo = json!({ "nome": "Folha", "grupo_leitura": "financeiro" });
        let (status, v) = pedir(&e, "POST", "/categorias", corpo).await;
        let ve = c.get("/canais").await.to_string().contains("Folha");
        assert!(
            !ve,
            "FALHA F2: {status} {v}; 'financeiro' (grupo do AD pretendido) era equipe do delegado"
        );
    }

    // ---- G e I: outras gravações com a permissão retirada no meio ----

    async fn cenario(a: &Ambiente, e: &Cliente) -> (i64, Cliente, i64, i64, i64) {
        let (id, c) = conta(a, e, "editor").await;
        let (g, canal) = grupo(e, "Obra", Some("rede")).await;
        dar(e, g, json!([{ "usuario": id, "nivel": 2 }])).await;
        let doc = doc_em(e, canal, "rascunho").await;
        let (_, fechado) = grupo(e, "Cofre", Some("rede")).await;
        (g, c, canal, doc, fechado)
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn restaurar_e_arquivar_conferem_o_canal_em_que_o_documento_esta() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let (_, c, canal, doc, fechado) = cenario(&a, &e).await;
        let corpo = json!({ "base_numero": 1, "titulo": "v2", "conteudo": "v2" });
        assert_eq!(
            pedir(&c, "POST", &format!("/documentos/{doc}/revisoes"), corpo)
                .await
                .0,
            201
        );
        for (metodo, rota, corpo) in [
            (
                "POST",
                format!("/documentos/{doc}/restaurar"),
                json!({ "numero": 1, "base_numero": 2 }),
            ),
            (
                "PUT",
                format!("/documentos/{doc}/arquivado"),
                json!({ "arquivado": true }),
            ),
        ] {
            sqlx::query("UPDATE documentos SET canal_id = $1 WHERE id = $2")
                .bind(canal)
                .bind(doc)
                .execute(&a.raiz)
                .await
                .unwrap();
            let (status, v) = durante(
                &a,
                "SELECT 1 FROM documentos FOR UPDATE",
                &c,
                metodo,
                rota,
                corpo,
                async |mut tx| {
                    sqlx::query("UPDATE documentos SET canal_id = $1 WHERE id = $2")
                        .bind(fechado)
                        .bind(doc)
                        .execute(&mut *tx)
                        .await
                        .unwrap();
                    tx.commit().await.unwrap();
                },
            )
            .await;
            assert!(matches!(status, 403 | 404), "{metodo}: {status} {v}");
        }
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn criar_documento_depois_de_retirada_a_permissao_nao_grava() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let (_, c, canal, _, _) = cenario(&a, &e).await;
        let corpo = json!({ "tipo": "doc", "canal_id": canal, "titulo": "n", "conteudo": "n" });
        let (status, v) = durante(&a,
            "SELECT pg_advisory_xact_lock(hashtext('permissoes'))", &c, "POST", "/documentos".into(), corpo,
            async |mut tx| {
                sqlx::query("DELETE FROM acessos WHERE usuario_id = (SELECT id FROM usuarios WHERE login = 'editor')")
                    .execute(&mut *tx).await.unwrap();
                tx.commit().await.unwrap();
            }).await;
        assert!(matches!(status, 403 | 404), "{status} {v}");
    }

    // ---- H e E3: AD vencido por outras rotas ----

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn ad_parado_nao_muda_permissao_por_nenhuma_rota() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let ana = Cliente::ad(&a, "ana").await;
        let id = usuario(&a, "ana").await;
        let (g, canal) = grupo(&e, "Meu", None).await;
        let (g2, _) = grupo(&e, "Outro", None).await;
        for x in [g, g2] {
            dar(
                &e,
                x,
                json!([{ "usuario": id, "nivel": 3 }, { "todos": true, "nivel": 2 }]),
            )
            .await;
        }
        let time = equipe(&e, "Time", &[], &[id]).await;
        let doc = doc_em(&e, canal, "d").await;
        let destino = criar(
            &e,
            "/canais",
            json!({ "categoria_id": g2, "nome": "x", "grupo_leitura": null }),
        )
        .await;
        assert_eq!(ana.confirmar("senha-ana").await, 204);
        ad_parado(&a).await;
        for (metodo, rota, corpo) in [
            (
                "PUT",
                format!("/categorias/{g}"),
                json!({ "nome": "Meu", "grupo_leitura": "rede" }),
            ),
            (
                "PUT",
                format!("/canais/{canal}"),
                json!({ "categoria_id": g2, "nome": "c", "grupo_leitura": null }),
            ),
            (
                "PUT",
                format!("/canais/{canal}"),
                json!({ "categoria_id": g, "nome": "c", "grupo_leitura": "rede" }),
            ),
            (
                "POST",
                "/canais".into(),
                json!({ "categoria_id": g, "nome": "n", "grupo_leitura": "rede" }),
            ),
            (
                "PUT",
                format!("/canais/{canal}/acessos"),
                json!({ "propria": false, "itens": [] }),
            ),
            (
                "PUT",
                format!("/equipes/{time}"),
                json!({ "membros": [id], "responsaveis": [id] }),
            ),
            (
                "PUT",
                format!("/documentos/{doc}/canal"),
                json!({ "canal_id": destino }),
            ),
        ] {
            let (status, v) = pedir(&ana, metodo, &rota, corpo).await;
            assert_eq!(status, 503, "{metodo} {rota}: {v}");
        }
    }

    // ---- Suspeitas ----

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn entrada_com_a_senha_antiga_durante_o_refazer_nao_sobrevive() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let (id, _) = conta(&a, &e, "maria").await;
        let mut senha = SENHA.to_string();
        for volta in 0..24u64 {
            let rota = format!("/contas/{id}/senha");
            let (entrada, v) = tokio::join!(
                async {
                    tokio::time::sleep(Duration::from_millis(volta * 3 % 40)).await;
                    Cliente::entrar(&a, "/sessao/local", "maria", &senha).await
                },
                gravar(&e, "POST", &rota, json!({}))
            );
            if let Ok(velha) = entrada {
                assert_eq!(
                    velha.pedir("GET", "/sessao", None).await.0,
                    401,
                    "volta {volta}"
                );
            }
            // A nova vira definitiva para a volta seguinte.
            let inicial = v["senha_inicial"].as_str().unwrap().to_string();
            let c = Cliente::entrar(&a, "/sessao/local", "maria", &inicial)
                .await
                .unwrap();
            senha = format!("uma senha bem comprida {volta} nova");
            assert_eq!(
                c.status(
                    "POST",
                    "/sessao/senha",
                    json!({ "atual": inicial, "nova": senha })
                )
                .await,
                204
            );
        }
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn emergencia_com_login_ja_usado_por_conta_comum_entra() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        conta(&a, &e, "resgate").await;
        // infra/conta-local.sh refeito com outro login, e a API reiniciada.
        let dir = PathBuf::from(std::env::var("TESTE_BAO_DIR").unwrap());
        let c = &a.estado.cfg;
        let estado = Arc::new(Estado::novo(Config {
            pool: c.pool.clone(),
            cofre: Cofre::novo(
                std::env::var("TESTE_BAO").unwrap(),
                dir.join("role_id"),
                dir.join("secret_id"),
            ),
            diretorio: c.diretorio.clone(),
            local: Some(ContaLocal {
                login: "resgate".into(),
                hash: crate::sessao::hash_senha(SENHA_LOCAL).unwrap(),
            }),
            chave_hmac: c.chave_hmac.clone(),
            grupo_acesso: c.grupo_acesso.clone(),
            grupo_admin: c.grupo_admin.clone(),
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
        let outro = Cliente {
            app: crate::app(estado, &dir),
            cookie: None,
            csrf: None,
        };
        let (status, v) = pedir(
            &outro,
            "POST",
            "/sessao/local",
            json!({ "login": "resgate", "senha": SENHA_LOCAL }),
        )
        .await;
        assert!(
            status == 200,
            "FALHA S3: {status} {v}; a emergência não entra"
        );
    }

    // ---- O que as correções abriram: esperas cruzadas ----

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn sincronia_e_mudanca_de_equipe_nao_se_travam() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        Cliente::ad(&a, "ana").await;
        let (resp, _) = conta(&a, &e, "resp").await;
        let (novo, _) = conta(&a, &e, "novo").await;
        let time = equipe(&e, "Time", &[], &[resp]).await;
        e.segredo("Time", "Valor-do-time-3301").await;
        // Só alarga a janela entre o evento e a segunda fotografia.
        sql(
            &a,
            "CREATE FUNCTION demora() RETURNS trigger LANGUAGE plpgsql AS
                 $$ BEGIN PERFORM pg_sleep(1.5); RETURN NEW; END $$;
                 CREATE TRIGGER demora AFTER INSERT ON auditoria FOR EACH ROW
                 WHEN (NEW.acao = 'segredo.novo_revelador') EXECUTE FUNCTION demora()",
        )
        .await;
        let corpo = json!({ "membros": [novo], "responsaveis": [resp] });
        let rota = format!("/equipes/{time}");
        let quem = e.clone();
        let pedido = tokio::spawn(async move { pedir(&quem, "PUT", &rota, corpo).await });
        esperar(&a, "PgSleep", &pedido).await;
        // O que `definir_usuario_ativo` faz: trava a linha da pessoa e depois audita.
        let mut tx = a.raiz.begin().await.unwrap();
        sqlx::query("UPDATE usuarios SET nome = nome WHERE login = 'ana'")
            .execute(&mut *tx)
            .await
            .unwrap();
        let outro = sqlx::query("SELECT auditar(NULL, 'usuario.desativado', 'usuario:1')")
            .execute(&mut *tx)
            .await;
        let outro = match outro {
            Ok(_) => tx.commit().await.map(|_| ()),
            Err(x) => Err(x),
        };
        let (status, v) = pedido.await.unwrap();
        assert!(
            outro.is_ok() && status != 500,
            "FALHA N3: pedido {status} {v}; sincronia {outro:?}"
        );
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn importar_pacote_e_editar_nao_se_travam() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let doc = doc_em(&e, 1, "do pacote").await;
        let corpo = json!({ "base_numero": 1, "titulo": "t", "conteudo": "edição" });
        let mut erro_do_outro = None;
        // `pacote importar` tem a fila exclusiva e depois trava o documento.
        let (status, v) = durante(
            &a,
            "SELECT pg_advisory_xact_lock(hashtext('permissoes'))",
            &e,
            "POST",
            format!("/documentos/{doc}/revisoes"),
            corpo,
            |mut tx| {
                let erro = &mut erro_do_outro;
                async move {
                    let r = sqlx::query("SELECT 1 FROM documentos FOR UPDATE")
                        .execute(&mut *tx)
                        .await;
                    *erro = r.err().map(|x| x.to_string());
                    tx.rollback().await.unwrap();
                }
            },
        )
        .await;
        assert!(
            status == 201 && erro_do_outro.is_none(),
            "FALHA N4: edição {status} {v}; importação {erro_do_outro:?}"
        );
    }

    // ---- Registros ----

    async fn auditor_com(a: &Ambiente, e: &Cliente, poderes: &[&str]) -> Cliente {
        let (id, c) = conta(a, e, "auditor").await;
        papel(e, "Olheiro", poderes, &[id], &[]).await;
        c
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn evento_oculto_nao_sai_por_filtro_pagina_nem_csv() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let c = auditor_com(&a, &e, &["auditoria"]).await;
        let (_, canal) = grupo(&e, "Demissoes", Some("rede")).await;
        let doc = doc_em(&e, canal, "isca-oculta").await;
        let corpo = json!({ "tipo": "doc", "canal_id": canal, "titulo": "isca2", "conteudo": "Senha: ||Valor-isca-1199||", "grupo_segredo": "equipe" });
        let (status, v) = pedir(&e, "POST", "/documentos", corpo).await;
        assert_eq!(status, 201, "{v}");
        let segredo = v["segredos"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(e.revelar(&segredo).await.0, 200);
        let emerg = usuario(&a, "local").await;
        let mut vistos = String::new();
        for filtro in [
            "".into(),
            format!("&pessoa={emerg}"),
            "&tipo=documentos".into(),
            "&tipo=senhas".into(),
            "&tipo=permissoes".into(),
            "&acao=documento.criado".into(),
            "&acao=segredo.revelado".into(),
        ] {
            let mut antes = String::new();
            for _ in 0..80 {
                let v = c.get(&format!("/auditoria?limite=1{filtro}{antes}")).await;
                vistos += &v.to_string();
                let Some(p) = v["proximo"].as_i64() else {
                    break;
                };
                antes = format!("&antes={p}");
            }
        }
        let (status, v) = pedir(&c, "POST", "/auditoria/csv", json!({})).await;
        assert_eq!(status, 200);
        vistos += &v.to_string();
        for isca in [
            "Demissoes".to_string(),
            "isca".into(),
            segredo,
            format!("/documentos/{doc}\""),
        ] {
            assert!(!vistos.contains(&isca), "{isca} apareceu");
        }
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn total_do_download_alheio_nao_conta_eventos_ocultos() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let c = auditor_com(&a, &e, &["auditoria"]).await;
        let (_, canal) = grupo(&e, "Demissoes", Some("rede")).await;
        for i in 0..3 {
            doc_em(&e, canal, &format!("oculto {i}")).await;
        }
        assert_eq!(
            pedir(
                &e,
                "POST",
                "/auditoria/csv",
                json!({ "tipo": "documentos" })
            )
            .await
            .0,
            200
        );
        let meus = c.get("/auditoria?tipo=documentos").await["itens"]
            .as_array()
            .unwrap()
            .len() as i64;
        let v = c.get("/auditoria?acao=registros.baixados").await;
        let dele = v["itens"][0]["detalhes"]["linhas"].as_i64();
        assert!(
            dele.is_none_or(|n| n <= meus),
            "FALHA R1: vejo {meus} eventos de documento, o total alheio diz {dele:?}"
        );
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn pacote_barrado_nao_revela_o_nome_do_grupo_oculto() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let c = auditor_com(&a, &e, &["auditoria"]).await;
        grupo(&e, "Demissoes 2027", Some("rede")).await;
        // O evento que pacote.rs grava quando a importação é barrada.
        let emerg = usuario(&a, "local").await;
        crate::sessao::auditar(
            &a.estado,
            Some(emerg),
            "texto.barrado",
            json!({ "pacote": "demissoes-2027", "arquivos": 4 }),
        )
        .await
        .unwrap();
        let v = c.get("/auditoria?tipo=barrados").await.to_string();
        assert!(!v.contains("demissoes-2027"), "FALHA R2: {v}");
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn grupo_da_ia_com_o_mesmo_nome_nao_abre_o_evento_de_pacote_oculto() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let c = auditor_com(&a, &e, &["auditoria", "espaco_ia"]).await;
        grupo(&e, "Demissoes", Some("rede")).await;
        let emerg = usuario(&a, "local").await;
        sqlx::query("SELECT auditar($1, 'pacote.exportado', 'pacote:demissoes', $2)")
            .bind(emerg)
            .bind(json!({ "grupo": "Demissoes", "arquivos": 7, "com_restritos": true }))
            .execute(&a.raiz)
            .await
            .unwrap();
        let ve = async || {
            c.get("/auditoria?tipo=pacotes").await["itens"]
                .as_array()
                .unwrap()
                .len()
        };
        assert_eq!(ve().await, 0);
        criar(
            &c,
            "/categorias",
            json!({ "nome": "Demissoes", "espaco": "ia", "grupo_leitura": null }),
        )
        .await;
        assert_eq!(ve().await, 0, "FALHA R3: o evento do grupo oculto apareceu");
    }

    /// Grava o CSV para conferir numa planilha de verdade .
    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn csv_neutraliza_o_comeco_da_celula() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        for t in ["=1+1", "@soma", "+1", "-1", "a;=2+3;b"] {
            doc_em(&e, 1, t).await;
        }
        let (status, v) = pedir(
            &e,
            "POST",
            "/auditoria/csv",
            json!({ "tipo": "documentos" }),
        )
        .await;
        assert_eq!(status, 200);
        let csv = v["csv"].as_str().unwrap();
        for t in ["\"'=1+1\"", "\"'@soma\"", "\"'+1\"", "\"'-1\""] {
            assert!(csv.contains(t), "{csv}");
        }
        if let Ok(destino) = std::env::var("SEGURANCA_CSV") {
            std::fs::write(destino, csv).unwrap();
        }
    }

    // ---- Consultas por conjunto contra a regra por pessoa do P1 ----

    const SORTEIO: &str = include_str!("seguranca_sorteio.sql");

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn conjunto_e_por_pessoa_dao_o_mesmo_em_dados_aleatorios() {
        let a = ambiente().await;
        sqlx::raw_sql(include_str!("seguranca_antigas.sql"))
            .execute(&a.raiz)
            .await
            .unwrap();
        let mut c = a.raiz.acquire().await.unwrap();
        let rodadas: i32 = std::env::var("SEGURANCA_RODADAS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(600);
        sqlx::raw_sql("SET jit = off")
            .execute(&mut *c)
            .await
            .unwrap();
        let mut volume = [0i64; 4];
        for r in 0..rodadas {
            sqlx::raw_sql("BEGIN; SET LOCAL session_replication_role = replica")
                .execute(&mut *c)
                .await
                .unwrap();
            sqlx::query("SELECT setseed($1)")
                .bind(f64::from(r) / f64::from(rodadas))
                .execute(&mut *c)
                .await
                .unwrap();
            sqlx::raw_sql(SORTEIO).execute(&mut *c).await.unwrap();
            let (diferencas, canais, segredos, grupos, poderosos): (
                Vec<String>,
                i64,
                i64,
                i64,
                i64,
            ) = sqlx::query_as(include_str!("seguranca_compara.sql"))
                .fetch_one(&mut *c)
                .await
                .unwrap();
            assert!(diferencas.is_empty(), "rodada {r}: {diferencas:?}");
            for (s, n) in volume.iter_mut().zip([canais, segredos, grupos, poderosos]) {
                *s += n;
            }
            sqlx::raw_sql("ROLLBACK").execute(&mut *c).await.unwrap();
        }
        println!(
            "MEDIDA {rodadas} rodadas iguais; canais, segredos, grupos, pessoas com poder: {volume:?}"
        );
        assert!(volume.iter().all(|n| *n > 0));
    }

    // ---- Código da prévia: alvo, autor e validade ----

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn codigo_da_previa_nao_serve_em_outro_alvo() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let (resp, c) = conta(&a, &e, "resp").await;
        let (novo, _) = conta(&a, &e, "novo").await;
        let t1 = equipe(&e, "T1", &[], &[resp]).await;
        let t2 = equipe(&e, "T2", &[], &[resp]).await;
        grupo(&e, "G1", Some("T1")).await;
        grupo(&e, "G2", Some("T2")).await;
        let mut corpo = json!({ "membros": [novo], "responsaveis": [resp] });
        let (status, v) = pedir(&e, "PUT", &format!("/equipes/{t1}"), corpo.clone()).await;
        assert_eq!(status, 409, "{v}");
        corpo["previa"] = v["previa"]["previa"].clone();
        assert_eq!(
            pedir(&c, "PUT", &format!("/equipes/{t2}"), corpo.clone())
                .await
                .0,
            409,
            "outro alvo"
        );
        let autor = pedir(&c, "PUT", &format!("/equipes/{t1}"), corpo.clone())
            .await
            .0;
        gravar(
            &e,
            "PUT",
            &format!("/equipes/{t1}"),
            json!({ "membros": [], "responsaveis": [resp] }),
        )
        .await;
        let repetido = pedir(&c, "PUT", &format!("/equipes/{t1}"), corpo).await.0;
        println!("MEDIDA código de outro autor: {autor}; repetido depois de desfazer: {repetido}");
    }

    // ---- custo ----

    #[tokio::test]
    #[ignore = "medição"]
    async fn custo_200_pessoas_300_canais_2000_segredos() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        for s in [
            "INSERT INTO usuarios (login, nome, tipo) SELECT 'p'||n, 'p'||n, 'local' FROM generate_series(1,200) n",
            "INSERT INTO equipes (nome) SELECT 't'||n FROM generate_series(1,20) n",
            "INSERT INTO equipe_membros (equipe_id, usuario_id) SELECT q.id, u.id FROM equipes q
               JOIN usuarios u ON u.login LIKE 'p%' AND u.id % 20 = q.id % 20 WHERE q.nome ~ '^t[0-9]'",
            "INSERT INTO categorias (nome) SELECT 'g'||n FROM generate_series(1,30) n",
            "INSERT INTO acessos (categoria_id, todos, nivel) SELECT id, true, 2 FROM categorias WHERE nome ~ '^g[0-9]'",
            "INSERT INTO acessos (categoria_id, usuario_id, nivel) SELECT id,
               (SELECT id FROM usuarios WHERE login = 'p1'), 3 FROM categorias WHERE nome ~ '^g[0-9]'",
            "INSERT INTO canais (categoria_id, nome) SELECT g.id, 'c'||n FROM generate_series(1,300) n
               JOIN LATERAL (SELECT id FROM categorias WHERE nome = 'g'||(1 + n % 30)) g ON true",
            "INSERT INTO segredos (id, rotulo, tipo, caminho_cofre, grupo_leitura, criado_por, alterado_por, responsavel_id, canal_id)
               SELECT 'm'||lpad(n::text, 7, '0'), 's', 'senha', 'medida/'||n, 't1', u.id, u.id, u.id, c.id FROM generate_series(1,2000) n
               JOIN LATERAL (SELECT id FROM usuarios WHERE login = 'p1') u ON true
               JOIN LATERAL (SELECT id FROM canais WHERE nome = 'c'||(1 + n % 300)) c ON true",
            "INSERT INTO reveladores (segredo_id, equipe_id) SELECT s.id, q.id FROM segredos s
               JOIN equipes q ON q.nome = 't'||(1 + ('x'||substr(md5(s.id),1,6))::bit(24)::int % 20)",
            "ANALYZE",
        ] {
            sqlx::query(s).execute(&a.raiz).await.unwrap();
        }
        let p = usuario(&a, "p1").await;
        let mut conexao = a.estado.cfg.pool.acquire().await.unwrap();
        let t = Instant::now();
        for _ in 0..10 {
            crate::acesso::Visao::ler(&mut conexao, &crate::sessao::sessao_local(p))
                .await
                .unwrap();
        }
        println!("MEDIDA Visao::ler: {:?}", t.elapsed() / 10);
        let mut tx = sqlx::Connection::begin(&mut *conexao).await.unwrap();
        let t = Instant::now();
        let n = crate::permissoes::fotografar(&mut tx).await.unwrap().len();
        println!("MEDIDA fotografar: {:?} ({n} efeitos)", t.elapsed());
        tx.rollback().await.unwrap();
        drop(conexao);
        let time: i64 = sqlx::query_scalar("SELECT id FROM equipes WHERE nome = 't1'")
            .fetch_one(&a.raiz)
            .await
            .unwrap();
        let rota = format!("/equipes/{time}");
        let mut corpo = json!({ "membros": [p], "responsaveis": [p] });
        let t = Instant::now();
        let (status, v) = pedir(&e, "PUT", &rota, corpo.clone()).await;
        println!("MEDIDA prévia: {:?} {status}", t.elapsed());
        corpo["previa"] = v["previa"]["previa"].clone();
        let t = Instant::now();
        let status = pedir(&e, "PUT", &rota, corpo).await.0;
        println!("MEDIDA gravação: {:?} {status}", t.elapsed());
    }

    // ---- I (editar e trocar), J, D e H por outros caminhos ----

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn editar_e_trocar_senha_com_a_permissao_retirada_no_meio_nao_grava() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let (_, c, _, doc, _) = cenario(&a, &e).await;
        let corpo = json!({ "base_numero": 1, "titulo": "v2", "conteudo": "v2" });
        let (status, v) = durante(&a, "SELECT 1 FROM documentos FOR UPDATE", &c, "POST",
            format!("/documentos/{doc}/revisoes"), corpo,
            async |mut tx| {
                sqlx::query("DELETE FROM acessos WHERE usuario_id = (SELECT id FROM usuarios WHERE login = 'editor')")
                    .execute(&mut *tx).await.unwrap();
                tx.commit().await.unwrap();
            }).await;
        assert!(matches!(status, 403 | 404), "editar: {status} {v}");

        let (dono, d) = conta(&a, &e, "dono").await;
        let (outro, o) = conta(&a, &e, "outro").await;
        let (resp, _) = conta(&a, &e, "resp").await;
        equipe(&e, "Time", &[dono, outro], &[resp]).await;
        let s = d.segredo("Time", "Valor-antes-7731").await;
        let (status, v) = durante(&a, "SELECT 1 FROM segredos FOR UPDATE", &o, "PUT",
            format!("/segredos/{s}/valor"), json!({ "valor": "Valor-depois-7732" }),
            async |mut tx| {
                sqlx::query("DELETE FROM equipe_membros WHERE usuario_id = (SELECT id FROM usuarios WHERE login = 'outro')")
                    .execute(&mut *tx).await.unwrap();
                tx.commit().await.unwrap();
            }).await;
        assert_eq!(status, 404, "trocar: {v}");
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn senha_inicial_vencida_nao_vira_definitiva() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let v = gravar(
            &e,
            "POST",
            "/contas",
            json!({ "login": "lento", "nome": "lento" }),
        )
        .await;
        let inicial = v["senha_inicial"].as_str().unwrap().to_string();
        let c = Cliente::entrar(&a, "/sessao/local", "lento", &inicial)
            .await
            .unwrap();
        sql(&a, "UPDATE senhas_contas SET vence_em = now() - interval '1 second' WHERE vence_em IS NOT NULL").await;
        for (metodo, rota, corpo) in [
            (
                "POST",
                "/sessao/senha",
                json!({ "atual": inicial, "nova": "outra senha bem comprida 1" }),
            ),
            ("POST", "/sessao/confirmar", json!({ "senha": inicial })),
            ("GET", "/canais", json!({})),
            ("GET", "/documentos/1", json!({})),
        ] {
            let (status, v) = pedir(&c, metodo, rota, corpo).await;
            println!(
                "MEDIDA J {metodo} {rota}: {status} {}",
                v.to_string().chars().take(80).collect::<String>()
            );
        }
        let nova =
            Cliente::entrar(&a, "/sessao/local", "lento", "outra senha bem comprida 1").await;
        assert!(nova.is_err(), "a senha vencida virou definitiva");
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn quem_ve_e_troca_de_grupo_pedem_previa() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        Cliente::ad(&a, "ana").await;
        let (g, canal) = grupo(&e, "Fechado", Some("outros")).await;
        let (aberto, _) = grupo(&e, "Aberto", Some("equipe")).await;
        for (rota, corpo) in [
            (
                format!("/categorias/{g}"),
                json!({ "nome": "Fechado", "grupo_leitura": "equipe" }),
            ),
            (
                format!("/canais/{canal}"),
                json!({ "categoria_id": aberto, "nome": "c", "grupo_leitura": null }),
            ),
        ] {
            let (status, v) = pedir(&e, "PUT", &rota, corpo).await;
            assert_eq!(status, 409, "{rota}: {v}");
        }
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn responsavel_com_ad_parado_nao_muda_quem_revela() {
        let a = ambiente().await;
        let e = emergencia(&a).await;
        let ana = Cliente::ad(&a, "ana").await;
        let (outro, _) = conta(&a, &e, "outro").await;
        assert_eq!(ana.confirmar("senha-ana").await, 204);
        let s = ana.segredo("rede", "Valor-da-rede-4412").await;
        ad_parado(&a).await;
        let corpo = json!({ "usuarios": [outro], "equipes": [] });
        let (status, v) = pedir(&ana, "PUT", &format!("/segredos/{s}/reveladores"), corpo).await;
        assert_eq!(status, 503, "{v}");
    }
}

#[tokio::test]
#[ignore = "precisa de testes/api.sh"]
async fn revisao_nao_sai_se_o_documento_muda_enquanto_a_consulta_espera() {
    let a = ambiente().await;
    let admin = Cliente::local(&a).await;
    assert_eq!(admin.confirmar(SENHA_LOCAL).await, 204);
    let ana = Cliente::ad(&a, "ana").await;
    let doc = ana.doc("Histórico reservado", "Corpo reservado").await;
    let (_, destino) = grupo(&admin, "Destino reservado", Some("outros")).await;

    let mut tx = a.raiz.begin().await.unwrap();
    sqlx::query("LOCK TABLE revisoes IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await
        .unwrap();
    let rota = format!("/documentos/{doc}/revisoes/1");
    let leitura = tokio::spawn(async move { ana.pedir("GET", &rota, None).await.0 });
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let esperou: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT FROM pg_stat_activity WHERE datname = current_database()
                   AND usename = 'lastro_app' AND wait_event_type = 'Lock'
                   AND query LIKE '%FROM revisoes r JOIN usuarios%')",
            )
            .fetch_one(&a.raiz)
            .await
            .unwrap();
            if esperou {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("a leitura deve esperar a trava das revisões");
    sqlx::query("UPDATE documentos SET canal_id = $2 WHERE id = $1")
        .bind(doc)
        .bind(destino)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(leitura.await.unwrap(), 404);
}
