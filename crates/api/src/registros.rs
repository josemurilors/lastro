//! Tela Registros (docs/registros.md): a auditoria filtrada pelo que a pessoa vê, em frases, o CSV
//! e o estado do sistema. Tudo exige o poder `auditoria`.

use std::sync::Arc;

use axum::{
    Json,
    extract::{MatchedPath, State},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    acesso::Visao,
    erro::{Consulta, Corpo, Erro, codigo},
    estado::Estado,
    sessao::Autenticado,
};

/// (ação gravada, tipo do filtro, frase). Ação fora daqui aparece com o nome técnico e sem tipo.
const FRASES: &[(&str, &str, &str)] = &[
    ("sessao.entrou", "entradas", "entrou"),
    ("sessao.local", "entradas", "entrou com conta local"),
    ("sessao.falhou", "entradas", "errou a entrada"),
    ("sessao.encerrada", "entradas", "encerrou outra sessão"),
    ("token.criado", "tokens", "criou o token"),
    ("token.revogado", "tokens", "revogou o token"),
    ("token.escrita", "tokens", "escreveu por token"),
    ("ia.chaves", "ia", "mudou o que as IAs podem"),
    ("ia.canal", "ia", "mudou a liberação do canal às IAs"),
    ("ia.alterada", "ia", "ajustou uma IA"),
    ("ia.arquivou", "ia", "arquivou o que uma IA criou"),
    (
        "senha.trocada",
        "entradas",
        "trocou a própria senha de entrada",
    ),
    (
        "livro.importado",
        "documentos",
        "importou um livro no canal",
    ),
    ("anexo.apagado", "documentos", "apagou uma imagem"),
    ("anexos.cota", "", "atingiu 90% da cota de imagens"),
    ("documento.criado", "documentos", "criou"),
    ("documento.editado", "documentos", "editou"),
    (
        "documento.restaurado",
        "documentos",
        "restaurou uma revisão de",
    ),
    ("documento.arquivado", "documentos", "arquivou"),
    ("documento.reativado", "documentos", "reativou"),
    ("documento.movido", "documentos", "moveu"),
    ("revisoes.expurgadas", "documentos", "expurgou revisões de"),
    ("segredo.criado", "senhas", "guardou a senha"),
    ("segredo.trocado", "senhas", "trocou o valor da senha"),
    ("segredo.revelado", "senhas", "revelou a senha"),
    (
        "senha.encontrada",
        "senhas",
        "cadastrou um valor que já estava escrito",
    ),
    (
        "segredo.reveladores",
        "permissoes",
        "mudou quem revela a senha",
    ),
    (
        "segredo.novo_revelador",
        "permissoes",
        "pôs pessoas numa equipe que revela a senha",
    ),
    ("acesso.alterado", "permissoes", "mudou o acesso de"),
    ("categoria.criada", "permissoes", "criou o grupo de canais"),
    (
        "categoria.alterada",
        "permissoes",
        "alterou o grupo de canais",
    ),
    (
        "categoria.apagada",
        "permissoes",
        "apagou o grupo de canais",
    ),
    ("canal.criado", "permissoes", "criou o canal"),
    ("canal.alterado", "permissoes", "alterou o canal"),
    ("conta.criada", "permissoes", "criou a conta"),
    ("conta.ativada", "permissoes", "ativou a conta"),
    ("conta.desativada", "permissoes", "desativou a conta"),
    ("conta.senha_refeita", "permissoes", "refez a senha de"),
    ("usuario.desativado", "permissoes", "desativou a pessoa"),
    ("usuario.reativado", "permissoes", "reativou a pessoa"),
    ("equipe.criada", "permissoes", "criou a equipe"),
    ("equipe.alterada", "permissoes", "alterou a equipe"),
    ("equipe.apagada", "permissoes", "apagou a equipe"),
    (
        "equipe.administradores",
        "permissoes",
        "ligou o grupo do AD à equipe",
    ),
    ("papel.criado", "permissoes", "criou o papel"),
    ("papel.alterado", "permissoes", "alterou o papel"),
    ("pacote.importado", "pacotes", "importou o pacote do grupo"),
    ("pacote.exportado", "pacotes", "exportou o pacote do grupo"),
    (
        "pacote.exportou_tudo",
        "pacotes",
        "exportou tudo que podia ler",
    ),
    (
        "texto.barrado",
        "barrados",
        "teve um texto barrado por conter senha ou chave",
    ),
    ("servidor.cadastrado", "", "cadastrou um servidor"),
    ("servidor.alterado", "", "alterou o cadastro de um servidor"),
    ("servidor.liberado", "", "liberou um servidor a uma IA"),
    ("servidor.retirado", "", "retirou o servidor de uma IA"),
    ("pedido.criado", "", "pediu um comando em um servidor"),
    ("pedido.aprovado", "", "aprovou um comando"),
    ("pedido.recusado", "", "recusou um comando"),
    (
        "pedido.cancelado",
        "",
        "teve um pedido de comando cancelado",
    ),
    ("pedido.iniciado", "", "teve um comando iniciado"),
    ("pedido.encerrado", "", "teve um comando encerrado"),
    ("copia.feita", "", "fez a cópia de segurança"),
    (
        "copia.falhou",
        "",
        "tentou a cópia de segurança, que falhou",
    ),
    ("registros.baixados", "", "baixou os registros em CSV"),
];

pub(crate) fn frase(acao: &str) -> Option<&'static str> {
    FRASES.iter().find(|f| f.0 == acao).map(|f| f.2)
}

const PAGINA_MAXIMA: i64 = 200;
const CSV_MAXIMO: i64 = 10_000;

/// Os mesmos filtros na lista e no CSV.
#[derive(Deserialize, Serialize, Default)]
pub struct Filtro {
    antes: Option<i64>,
    limite: Option<i64>,
    acao: Option<String>,
    tipo: Option<String>,
    pessoa: Option<i64>,
    /// Instantes em RFC 3339; `ate` fica de fora.
    de: Option<String>,
    ate: Option<String>,
}

/// Eventos visíveis, do mais novo para o mais antigo. O corte de visibilidade vem antes do
/// filtro e da paginação.
async fn eventos(estado: &Estado, v: &Visao, f: &Filtro, limite: i64) -> Result<Vec<Value>, Erro> {
    let tipo = f.tipo.as_deref().filter(|t| !t.is_empty());
    let acoes: Option<Vec<&str>> =
        tipo.map(|t| FRASES.iter().filter(|x| x.1 == t).map(|x| x.0).collect());
    // Os subplanos do corte de visibilidade encarecem o plano e ligam o JIT, que só para compilar
    // passa dos 300 ms do aceite.
    let mut tx = estado.cfg.pool.begin().await?;
    sqlx::query("SET LOCAL jit = off").execute(&mut *tx).await?;
    let itens: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object(
           'seq', a.seq, 'quando', a.quando, 'acao', a.acao, 'objeto', a.objeto,
           -- O total do download alheio contaria eventos que este auditor não vê.
           -- Contagens de grupo apagado com canal de lista própria: só a emergência.
           'detalhes', CASE WHEN a.acao = 'registros.baixados' AND a.ator_id IS DISTINCT FROM $11
                       THEN a.detalhes - 'linhas'
                       WHEN a.acao = 'categoria.apagada' AND NOT $6 AND EXISTS (
                         SELECT FROM canais c JOIN categorias g ON g.id = c.categoria_id
                         WHERE c.lista_propria
                           AND a.objeto IN ('categoria:' || g.id, 'categoria:' || g.pai_id))
                       THEN a.detalhes - 'canais' - 'paginas'
                       ELSE a.detalhes END,
           'ator', CASE WHEN u.id IS NOT NULL
                   THEN jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo, 'ia', u.ia) END,
           'alvo', CASE split_part(a.objeto, ':', 1)
             WHEN 'documento' THEN (SELECT jsonb_build_object('texto', r.titulo, 'link', '/documentos/' || d.id)
               FROM documentos d JOIN revisoes r ON r.documento_id = d.id AND r.numero = d.revisao_atual
               WHERE 'documento:' || d.id = a.objeto)
             WHEN 'segredo' THEN (SELECT jsonb_build_object('texto', s.rotulo, 'link', '/segredos')
               FROM segredos s WHERE 'segredo:' || s.id = a.objeto)
             WHEN 'canal' THEN (SELECT jsonb_build_object('texto', '#' || c.nome, 'link', '/canais/' || c.id)
               FROM canais c WHERE 'canal:' || c.id = a.objeto)
             WHEN 'categoria' THEN (SELECT jsonb_build_object('texto', g.nome)
               FROM categorias g WHERE 'categoria:' || g.id = a.objeto)
             WHEN 'usuario' THEN (SELECT jsonb_build_object('texto', p.nome, 'link', '/pessoas')
               FROM usuarios p WHERE 'usuario:' || p.id = a.objeto AND p.id IS DISTINCT FROM a.ator_id)
             WHEN 'equipe' THEN (SELECT jsonb_build_object('texto', e.nome)
               FROM equipes e WHERE 'equipe:' || e.id = a.objeto)
             WHEN 'papel' THEN (SELECT jsonb_build_object('texto', p.nome)
               FROM papeis p WHERE 'papel:' || p.id = a.objeto)
             ELSE CASE WHEN a.acao LIKE 'pacote.%'
                  THEN jsonb_build_object('texto', a.detalhes ->> 'grupo') END
           END,
           'complemento', CASE a.acao WHEN 'documento.movido' THEN
             (SELECT 'de #' || x.nome || ' para #' || y.nome FROM canais x, canais y
              WHERE x.id = (a.detalhes ->> 'de')::bigint AND y.id = (a.detalhes ->> 'para')::bigint)
           END)
         FROM (
           SELECT a.* FROM auditoria a
           WHERE ($1::bigint IS NULL OR a.seq < $1) AND ($2::text IS NULL OR a.acao = $2)
             AND ($7::text[] IS NULL OR a.acao = ANY($7)) AND ($8::bigint IS NULL OR a.ator_id = $8)
             AND ($9::text IS NULL OR a.quando >= $9::text::timestamptz)
             AND ($10::text IS NULL OR a.quando < $10::text::timestamptz)
             -- O que não se reconhece só aparece para a emergência.
             AND CASE CASE WHEN a.acao LIKE 'pacote.%'
                       OR a.acao = 'texto.barrado' AND a.detalhes ?| ARRAY['pacote', 'origem']
                     THEN 'pacote' ELSE split_part(a.objeto, ':', 1) END
               WHEN 'documento' THEN EXISTS (SELECT FROM documentos d
                 WHERE 'documento:' || d.id = a.objeto AND d.canal_id = ANY($4))
                 AND (a.acao <> 'documento.movido'
                      OR (a.detalhes ->> 'de')::bigint = ANY($4) AND (a.detalhes ->> 'para')::bigint = ANY($4))
               WHEN 'sistema' THEN a.acao = 'anexos.cota' OR $6
               WHEN 'anexo' THEN EXISTS (SELECT FROM anexos x LEFT JOIN documentos d ON d.id = x.documento_id
                 WHERE 'anexo:' || x.id = a.objeto AND (d.canal_id = ANY($4) OR (x.documento_id IS NULL AND x.autor_id = $11)))
               WHEN 'segredo' THEN EXISTS (SELECT FROM segredos s WHERE 'segredo:' || s.id = a.objeto
                 AND (s.canal_id IS NULL OR s.canal_id = ANY($4)))
               WHEN 'canal' THEN EXISTS (SELECT FROM unnest($4) c(id) WHERE 'canal:' || c.id = a.objeto)
               WHEN 'categoria' THEN EXISTS (SELECT FROM unnest($5) g(id) WHERE 'categoria:' || g.id = a.objeto)
                 OR EXISTS (SELECT FROM categorias g WHERE 'categoria:' || g.id = a.objeto
                      AND g.apagada_em IS NOT NULL AND ($6 OR veria_o_apagado($11, g.id)))
               -- O evento traz contagens: só para quem vê o grupo inteiro.
               -- Pelo id do grupo, nunca pelo nome; evento sem id fica para a emergência.
               WHEN 'pacote' THEN a.acao = 'pacote.exportou_tudo' OR $6 OR EXISTS (SELECT FROM categorias g
                 WHERE g.id = (a.detalhes ->> 'grupo_id')::bigint AND g.id = ANY($5) AND NOT EXISTS (
                   SELECT FROM canais c WHERE c.categoria_id = g.id AND c.id <> ALL($4)))
               WHEN 'usuario' THEN true
               WHEN 'equipe' THEN true
               WHEN 'papel' THEN true
               WHEN 'sessao' THEN true
               WHEN 'copia' THEN true
               WHEN 'registros' THEN true
               WHEN 'token' THEN true
               WHEN 'ia' THEN true
               ELSE $6 END
           ORDER BY a.seq DESC
           LIMIT $3) a
         LEFT JOIN usuarios u ON u.id = a.ator_id
         ORDER BY a.seq DESC",
    )
    .bind(f.antes)
    .bind(&f.acao)
    .bind(limite)
    .bind(&v.canais)
    .bind(&v.categorias)
    .bind(v.emergencia)
    .bind(acoes)
    .bind(f.pessoa)
    .bind(&f.de)
    .bind(&f.ate)
    .bind(v.usuario)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| match codigo(&e).as_deref() {
        Some("22007" | "22008") => Erro::Invalido("data inválida"),
        _ => e.into(),
    })?;
    Ok(itens)
}

async fn auditor(estado: &Estado, eu: &Autenticado) -> Result<Visao, Erro> {
    let v = Visao::de(estado, &eu.sessao).await?;
    v.exigir("auditoria")?;
    Ok(v)
}

pub async fn listar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Consulta(f): Consulta<Filtro>,
) -> Result<Json<Value>, Erro> {
    let v = auditor(&estado, &eu).await?;
    let limite = f.limite.unwrap_or(50).clamp(1, PAGINA_MAXIMA);
    let mut itens = eventos(&estado, &v, &f, limite).await?;
    for i in &mut itens {
        i["frase"] = i["acao"].as_str().and_then(frase).into();
    }
    let proximo = (itens.len() as i64 == limite).then(|| itens[itens.len() - 1]["seq"].clone());
    Ok(Json(json!({ "itens": itens, "proximo": proximo })))
}

/// Célula de CSV; o que a planilha executaria ganha um apóstrofo na frente.
fn celula(texto: &str) -> String {
    // Planilha que separa por `;` abre outra célula no meio desta: conta como começo também.
    let mut limpo = String::with_capacity(texto.len());
    let mut comeco = true;
    for c in texto.chars() {
        if comeco && "=+-@\t\r".contains(c) {
            limpo.push('\'');
        }
        comeco = c == ';';
        limpo.push(c);
    }
    format!("\"{}\"", limpo.replace('"', "\"\""))
}

/// Baixa o que está filtrado, até 10.000 linhas. O download vira evento.
pub async fn baixar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Corpo(f): Corpo<Filtro>,
) -> Result<Json<Value>, Erro> {
    let v = auditor(&estado, &eu).await?;
    // O filtro vai para a auditoria do download.
    for (campo, texto) in [("acao", &f.acao), ("tipo", &f.tipo)] {
        if let Some(texto) = texto
            && crate::documentos::tem_chave(texto).await?
        {
            return Err(Erro::PareceChave(campo));
        }
    }
    let itens = eventos(&estado, &v, &f, CSV_MAXIMO).await?;
    let mut csv = "quando,pessoa,ação,o que houve,alvo\r\n".to_string();
    for i in &itens {
        let acao = i["acao"].as_str().unwrap_or_default();
        let mut pessoa = i["ator"]["nome"].as_str().unwrap_or("sistema").to_string();
        if i["ator"]["ativo"] == false {
            pessoa += " (desativado)";
        }
        let mut houve = frase(acao).unwrap_or(acao).to_string();
        if let Some(c) = i["complemento"].as_str() {
            houve = format!("{houve} ({c})");
        }
        let linha = [
            i["quando"].as_str().unwrap_or_default(),
            &pessoa,
            acao,
            &houve,
            i["alvo"]["texto"].as_str().unwrap_or_default(),
        ];
        csv += &linha.map(celula).join(",");
        csv += "\r\n";
    }
    sqlx::query("SELECT auditar($1, 'registros.baixados', 'registros', $2)")
        .bind(eu.sessao.usuario)
        .bind(json!({ "linhas": itens.len(), "filtro": f }))
        .execute(&estado.cfg.pool)
        .await?;
    Ok(Json(json!({ "csv": csv })))
}

/// `/auditoria/pessoas` para o filtro, `/auditoria/sistema` para o estado e
/// `/auditoria/integridade` para conferir a cadeia (percorre a auditoria inteira).
pub async fn consultar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    rota: MatchedPath,
) -> Result<Json<Value>, Erro> {
    auditor(&estado, &eu).await?;
    let pool = &estado.cfg.pool;
    let resposta = match rota.as_str().rsplit('/').next().unwrap_or_default() {
        "pessoas" => {
            sqlx::query_scalar(
                "SELECT jsonb_build_object('itens', coalesce(jsonb_agg(jsonb_build_object(
                   'id', id, 'nome', nome, 'login', login, 'ativo', ativo) ORDER BY lower(nome)), '[]'))
                 FROM usuarios",
            )
            .fetch_one(pool)
            .await?
        }
        "sistema" => {
            let mut s: Value = sqlx::query_scalar(
                "SELECT jsonb_build_object(
                   'copia', (SELECT quando FROM auditoria WHERE acao = 'copia.feita' ORDER BY seq DESC LIMIT 1),
                   'copia_falhou', (SELECT a.quando FROM auditoria a WHERE a.acao = 'copia.falhou' AND a.seq >
                       coalesce((SELECT max(seq) FROM auditoria WHERE acao = 'copia.feita'), 0)
                     ORDER BY a.seq DESC LIMIT 1))",
            )
            .fetch_one(pool)
            .await?;
            s["ad_conferido"] = crate::identidade::ad_conferido(pool).await?;
            s["cofre"] = estado.cfg.cofre.disponivel().await.is_ok().into();
            s["ad"] = estado.cfg.modo.usa_ad().into();
            s
        }
        "integridade" => {
            let quebrada: Option<i64> = sqlx::query_scalar("SELECT verificar_auditoria()")
                .fetch_one(pool)
                .await?;
            json!({ "quebrada_em": quebrada })
        }
        _ => return Err(Erro::NaoEncontrado),
    };
    Ok(Json(resposta))
}
