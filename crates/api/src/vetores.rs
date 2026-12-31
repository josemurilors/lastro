//! Vetores da memória: modelo local opcional pelo Ollama. Sem ele, a busca é só por texto.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use lastro_core::secoes::{self, Secao};
use serde::Deserialize;
use serde_json::json;
use sqlx::PgConnection;

use crate::{erro::Erro, estado::Estado, memoria};

/// A pergunta não espera o modelo mais que isto.
const PRAZO_PERGUNTA: Duration = Duration::from_secs(2);
/// Em CPU ocupada, um lote leva dezenas de segundos.
const PRAZO_INDICE: Duration = Duration::from_secs(180);
const RECUO: Duration = Duration::from_secs(30);
const LOTE: i64 = 8;
const PROXIMOS: usize = 50;
const RESPOSTA_MAXIMA: usize = 4 << 20;

/// Nenhum dos dois traz texto enviado ou recebido.
#[derive(Debug)]
pub(crate) enum Falha {
    /// Respondeu que não, ou respondeu mal: pode ser um dos textos.
    Recusa(String),
    /// Não respondeu, ou está ocupado.
    Fora(String),
}

impl std::fmt::Display for Falha {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Falha::Recusa(e) | Falha::Fora(e)) = self;
        f.write_str(e)
    }
}

pub struct Modelo {
    url: String,
    nome: String,
    /// `None`: o padrão do Ollama, um por núcleo, que trava quando outros processos disputam a CPU.
    pub threads: Option<u32>,
    http: reqwest::Client,
    pub(crate) fora_ate: Mutex<Option<Instant>>,
}

impl Modelo {
    pub fn novo(url: &str, nome: &str) -> Self {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .expect("cliente HTTP");
        Modelo {
            url: format!("{}/api/embed", url.trim_end_matches('/')),
            nome: nome.into(),
            threads: None,
            http,
            fora_ate: Mutex::new(None),
        }
    }

    /// Gravado com cada vetor; o número muda se os prefixos mudarem.
    // shortcut: a mesma etiqueta com outros pesos não é percebida; comparar o digest se acontecer.
    pub fn id(&self) -> String {
        format!("{}/1", self.nome)
    }

    /// Vetores de norma 1, na ordem dos textos.
    async fn vetores(&self, textos: &[String], prazo: Duration) -> Result<Vec<Vec<f32>>, Falha> {
        #[derive(Deserialize)]
        struct Saida {
            embeddings: Vec<Vec<f32>>,
        }
        let rede = |e: reqwest::Error| Falha::Fora(e.without_url().to_string());
        let recusa = |e: &str| Falha::Recusa(e.into());
        let mut corpo = json!({"model": self.nome, "input": textos, "options": {"num_ctx": 2048}});
        if let Some(n) = self.threads {
            corpo["options"]["num_thread"] = n.into();
        }
        let pedido = self.http.post(&self.url).timeout(prazo).json(&corpo);
        let mut resposta = pedido.send().await.map_err(rede)?;
        if !resposta.status().is_success() {
            let status = resposta.status().as_u16();
            let falha = format!("respondeu {status}");
            return Err(match status {
                429 | 503 => Falha::Fora(falha),
                _ => Falha::Recusa(falha),
            });
        }
        let mut bytes = Vec::new();
        while let Some(parte) = resposta.chunk().await.map_err(rede)? {
            if bytes.len() + parte.len() > RESPOSTA_MAXIMA {
                return Err(recusa("resposta grande demais"));
            }
            bytes.extend_from_slice(&parte);
        }
        let mut vetores = serde_json::from_slice::<Saida>(&bytes)
            .map_err(|_| recusa("resposta inválida"))?
            .embeddings;
        let dimensao = vetores.first().map_or(0, Vec::len);
        if vetores.len() != textos.len() || !(1..=4096).contains(&dimensao) {
            return Err(recusa("resposta com quantidade ou dimensão errada"));
        }
        for v in &mut vetores {
            let norma = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            if v.len() != dimensao || !norma.is_normal() {
                return Err(recusa("resposta com vetor inválido"));
            }
            v.iter_mut().for_each(|x| *x /= norma);
        }
        Ok(vetores)
    }

    /// `None`: o modelo falhou agora ou há pouco, e a busca segue só por texto.
    pub async fn perguntas(&self, perguntas: &[String]) -> Option<Vec<Vec<f32>>> {
        if self
            .fora_ate
            .lock()
            .unwrap()
            .is_some_and(|ate| Instant::now() < ate)
        {
            return None;
        }
        let textos: Vec<String> = perguntas
            .iter()
            .map(|q| format!("task: search result | query: {q}"))
            .collect();
        match self.vetores(&textos, PRAZO_PERGUNTA).await {
            Ok(v) => Some(v),
            Err(e) => {
                eprintln!("modelo de vetores falhou na pergunta: {e}");
                *self.fora_ate.lock().unwrap() = Some(Instant::now() + RECUO);
                None
            }
        }
    }
}

/// Os trechos visíveis mais próximos de cada pergunta, em colunas para a consulta da busca.
#[derive(Default)]
pub struct Proximos {
    pub pergunta: Vec<i32>,
    pub documento: Vec<i64>,
    pub inicio: Vec<i32>,
    pub posicao: Vec<i32>,
}

// shortcut: traz todos os vetores visíveis a cada pergunta; índice no banco se o acervo crescer.
pub async fn proximos(
    tx: &mut PgConnection,
    modelo: &str,
    canais: &[i64],
    perguntas: &[Vec<f32>],
) -> Result<Proximos, Erro> {
    // O mesmo filtro de memoria_busca.sql.
    let trechos: Vec<(i64, i32, Vec<u8>)> = sqlx::query_as(
        "SELECT t.documento_id, t.inicio, t.vetor FROM documentos d
         JOIN canais c ON c.id = d.canal_id
         JOIN categorias g ON g.id = c.categoria_id
         JOIN revisoes r ON (r.documento_id, r.numero) = (d.id, d.revisao_atual)
         JOIN memoria_trechos t ON (t.documento_id, t.revisao) = (d.id, d.revisao_atual)
         WHERE d.canal_id = ANY($1) AND d.arquivado_em IS NULL
           AND c.arquivado_em IS NULL AND g.arquivada_em IS NULL AND r.expurgada_em IS NULL
           AND t.modelo = $2",
    )
    .bind(canais)
    .bind(modelo)
    .fetch_all(tx)
    .await?;
    let mut saida = Proximos::default();
    for (q, pergunta) in perguntas.iter().enumerate() {
        let mut notas: Vec<(f32, i64, i32)> = trechos
            .iter()
            .filter(|(_, _, v)| v.len() == pergunta.len() * 4)
            .map(|(id, inicio, v)| {
                let cosseno = v
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(pergunta)
                    .map(|(b, x)| f32::from_le_bytes(*b) * x)
                    .sum();
                (cosseno, *id, *inicio)
            })
            .collect();
        notas.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        for (i, (_, id, inicio)) in notas.into_iter().take(PROXIMOS).enumerate() {
            saida.pergunta.push(q as i32 + 1);
            saida.documento.push(id);
            saida.inicio.push(inicio);
            saida.posicao.push(i as i32 + 1);
        }
    }
    Ok(saida)
}

/// "Título > A > B" da seção `i`.
fn caminho(titulo: &str, secoes: &[Secao<'_>], i: usize) -> String {
    let mut pais: Vec<(usize, &str)> = Vec::new();
    for secao in &secoes[..=i] {
        let nivel = secao
            .texto
            .trim_start_matches(' ')
            .bytes()
            .take_while(|&b| b == b'#')
            .count();
        if nivel > 0 {
            pais.retain(|p| p.0 < nivel);
            pais.push((nivel, secao.titulo));
        }
    }
    std::iter::once(titulo)
        .chain(
            pais.iter()
                .map(|p| p.1)
                .filter(|&n| !n.is_empty() && n != titulo),
        )
        .collect::<Vec<_>>()
        .join(" > ")
}

/// Texto enviado ao modelo, sem a linha do cabeçalho; `None` se não sobra corpo.
fn documento(titulo: &str, secoes: &[Secao<'_>], i: usize, trecho: &str) -> Option<String> {
    let corpo = if trecho.trim_start().starts_with('#') {
        trecho.split_once('\n').map_or("", |(_, resto)| resto)
    } else {
        trecho
    };
    let corpo = corpo.trim();
    (!corpo.is_empty()).then(|| {
        format!(
            "title: {} | text: {corpo}",
            caminho(titulo, secoes, i.min(secoes.len() - 1))
        )
    })
}

#[derive(sqlx::FromRow)]
struct Pendente {
    id: i64,
    revisao: i32,
    inicio: i32,
    fim: i32,
    secao: i32,
    titulo: String,
    conteudo: String,
}

/// Indexa um lote do que falta e, com modelo, grava os vetores de outro. Devolve quantos gravou
/// (sem modelo, quantas notas indexou).
pub async fn rodada(estado: &Estado) -> Result<usize, String> {
    let pool = &estado.cfg.pool;
    let banco = |e: sqlx::Error| e.to_string();
    let canais: Vec<i64> = sqlx::query_scalar("SELECT id FROM canais WHERE NOT canal_apagado(id)")
        .fetch_all(pool)
        .await
        .map_err(banco)?;
    let mut tx = pool.begin().await.map_err(banco)?;
    let indexadas = memoria::indexar(&mut tx, &canais)
        .await
        .map_err(|e| format!("{e:?}"))?;
    tx.commit().await.map_err(banco)?;
    let Some(modelo) = &estado.cfg.modelo else {
        return Ok(indexadas);
    };

    // Sem transação: nada fica travado enquanto o modelo calcula.
    let pendentes: Vec<Pendente> = sqlx::query_as(
        "SELECT t.documento_id AS id, t.revisao, t.inicio, t.fim, t.secao, d.titulo, r.conteudo
         FROM memoria_trechos t
         JOIN documentos d ON (d.id, d.revisao_atual) = (t.documento_id, t.revisao)
         JOIN canais c ON c.id = d.canal_id
         JOIN categorias g ON g.id = c.categoria_id
         JOIN revisoes r ON (r.documento_id, r.numero) = (t.documento_id, t.revisao)
         WHERE t.modelo IS DISTINCT FROM $1 AND d.arquivado_em IS NULL
           AND c.arquivado_em IS NULL AND g.arquivada_em IS NULL AND g.apagada_em IS NULL
           AND r.expurgada_em IS NULL
         ORDER BY t.documento_id, t.inicio LIMIT $2",
    )
    .bind(modelo.id())
    .bind(LOTE)
    .fetch_all(pool)
    .await
    .map_err(banco)?;

    let textos: Vec<Option<String>> = pendentes
        .iter()
        .map(|p| {
            let trecho = &p.conteudo[p.inicio as usize..p.fim as usize];
            let secoes = secoes::cortar(&p.conteudo);
            documento(&p.titulo, &secoes, p.secao as usize, trecho)
        })
        .collect();
    let mut enviar: Vec<String> = textos.iter().flatten().cloned().collect();
    // Parado, um pedido curto mantém o modelo carregado: frio, ele não cabe no prazo da pergunta.
    if pendentes.is_empty() {
        enviar.push("aquecer".into());
    }
    let mut vetores = if enviar.is_empty() {
        Vec::new()
    } else {
        calcular(modelo, &enviar).await.map_err(|e| e.to_string())?
    }
    .into_iter();
    *modelo.fora_ate.lock().unwrap() = None;
    if pendentes.is_empty() {
        return Ok(0);
    }

    let (mut ids, mut revisoes, mut inicios, mut fins, mut valores) =
        (vec![], vec![], vec![], vec![], vec![]);
    for (p, texto) in pendentes.iter().zip(&textos) {
        ids.push(p.id);
        revisoes.push(p.revisao);
        inicios.push(p.inicio);
        fins.push(p.fim);
        // Trecho sem corpo ganha vetor vazio, para não voltar à fila.
        let vetor = texto.as_ref().and_then(|_| vetores.next());
        valores.push(
            vetor
                .into_iter()
                .flatten()
                .flat_map(f32::to_le_bytes)
                .collect::<Vec<u8>>(),
        );
    }
    // Só UPDATE: a linha apagada durante o cálculo (expurgo, edição) continua apagada.
    let gravados = sqlx::query(
        "UPDATE memoria_trechos t SET vetor = v.vetor, modelo = $1
         FROM unnest($2::bigint[], $3::int[], $4::int[], $5::int[], $6::bytea[])
              v(id, revisao, inicio, fim, vetor)
         WHERE (t.documento_id, t.revisao, t.inicio, t.fim) = (v.id, v.revisao, v.inicio, v.fim)",
    )
    .bind(modelo.id())
    .bind(ids)
    .bind(revisoes)
    .bind(inicios)
    .bind(fins)
    .bind(valores)
    .execute(pool)
    .await
    .map_err(banco)?
    .rows_affected();
    Ok(gravados as usize)
}

/// Os vetores de um lote. Se o modelo recusa o lote, um a um: o trecho recusado fica sem vetor
/// (só texto) e a fila anda. Vazio marca o recusado.
async fn calcular(modelo: &Modelo, textos: &[String]) -> Result<Vec<Vec<f32>>, Falha> {
    let falha = match modelo.vetores(textos, PRAZO_INDICE).await {
        Err(Falha::Recusa(e)) => e,
        outra => return outra,
    };
    let mut vetores = Vec::new();
    for texto in textos {
        match modelo
            .vetores(std::slice::from_ref(texto), PRAZO_INDICE)
            .await
        {
            Ok(v) => vetores.extend(v),
            Err(Falha::Recusa(_)) => vetores.push(Vec::new()),
            Err(fora) => return Err(fora),
        }
    }
    // Se nada passa, o problema é o modelo, não um trecho: tudo volta para a fila.
    let recusados = vetores.iter().filter(|v| v.is_empty()).count();
    if recusados == vetores.len() {
        modelo.vetores(&["aquecer".into()], PRAZO_INDICE).await?;
    }
    eprintln!("modelo de vetores recusou {recusados} trecho(s), que ficam só no texto: {falha}");
    Ok(vetores)
}

/// Laço de fundo da API.
pub async fn manter(estado: Arc<Estado>) {
    loop {
        match rodada(&estado).await {
            Ok(0) => tokio::time::sleep(RECUO).await,
            Ok(_) => {}
            Err(e) => {
                eprintln!("índice da memória não atualizado: {e}");
                tokio::time::sleep(RECUO * 2).await;
            }
        }
    }
}
