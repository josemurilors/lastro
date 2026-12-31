-- shortcut: a frequência varre os trechos visíveis; medir antes de otimizar para acervos maiores.
WITH notas AS MATERIALIZED (
    SELECT d.id, d.titulo, d.revisao_atual,
           lower(unaccent(trim(d.titulo))) ~ '-historico(\.md)?$' AS historico
    FROM documentos d
    JOIN canais c ON c.id = d.canal_id
    JOIN categorias g ON g.id = c.categoria_id
    JOIN revisoes r ON (r.documento_id, r.numero) = (d.id, d.revisao_atual)
    WHERE d.canal_id = ANY($1) AND d.arquivado_em IS NULL
      AND c.arquivado_em IS NULL AND g.arquivada_em IS NULL AND r.expurgada_em IS NULL
), trechos AS MATERIALIZED (
    SELECT t.* FROM notas n JOIN memoria_trechos t
      ON (t.documento_id, t.revisao) = (n.id, n.revisao_atual)
), perguntas AS (
    SELECT DISTINCT lower(unaccent(trim(q))) AS pergunta FROM unnest($2::text[]) p(q)
), termos AS (
    SELECT pergunta, termo FROM perguntas
    CROSS JOIN LATERAL (
        SELECT termo FROM unnest(tsvector_to_array(to_tsvector('pt_sem_acento', pergunta))) u(termo)
        LIMIT 48
    ) l
), acertos AS MATERIALIZED (
    SELECT t.pergunta, t.termo, p.documento_id, p.inicio
    FROM termos t JOIN trechos p ON p.termos @> ARRAY[t.termo]
), pesos AS (
    SELECT pergunta, termo,
           1 + ln((1 + (SELECT count(*) FROM trechos))::float8 / (1 + count(*))) AS idf
    FROM acertos GROUP BY pergunta, termo
), lexical AS (
    SELECT pergunta, documento_id, inicio, sum(idf ORDER BY termo) AS pontos
    FROM acertos JOIN pesos USING (pergunta, termo)
    GROUP BY pergunta, documento_id, inicio
), titulos AS MATERIALIZED (
    SELECT n.id, p.pergunta,
           greatest(word_similarity(lower(unaccent(n.titulo)), p.pergunta),
                    word_similarity(p.pergunta, lower(unaccent(n.titulo)))) AS pontos
    FROM notas n CROSS JOIN perguntas p
), sentido AS (
    SELECT lower(unaccent(trim(($2::text[])[v.q]))) AS pergunta, v.documento_id, v.inicio,
           min(v.posicao) AS posicao
    FROM unnest($3::int[], $4::bigint[], $5::int[], $6::int[]) v(q, documento_id, inicio, posicao)
    GROUP BY 1, 2, 3
), ranks AS (
    SELECT t.documento_id, t.inicio, t.secao, s.pergunta,
           l.pontos AS lexical, s.pontos AS titulo, v.posicao AS vr,
           rank() OVER (PARTITION BY s.pergunta ORDER BY l.pontos DESC NULLS LAST) AS lr,
           rank() OVER (PARTITION BY s.pergunta ORDER BY s.pontos DESC) AS tr
    FROM trechos t JOIN titulos s ON s.id = t.documento_id
    LEFT JOIN lexical l ON (l.pergunta, l.documento_id, l.inicio) =
                           (s.pergunta, t.documento_id, t.inicio)
    LEFT JOIN sentido v ON (v.pergunta, v.documento_id, v.inicio) =
                           (s.pergunta, t.documento_id, t.inicio)
    WHERE l.pontos IS NOT NULL OR s.pontos >= 0.28 OR v.posicao IS NOT NULL
), fusao AS (
    SELECT documento_id, inicio, secao,
           sum((CASE WHEN lexical IS NOT NULL THEN 1.5::float8 / (12 + lr) ELSE 0 END
              + CASE WHEN titulo >= 0.28 THEN 1.0::float8 / (12 + tr) ELSE 0 END
              + CASE WHEN vr IS NOT NULL THEN 1.0::float8 / (12 + vr) ELSE 0 END)
               ORDER BY pergunta) AS pontos,
           bool_or(lexical IS NOT NULL OR titulo >= 0.46) AS forte
    FROM ranks GROUP BY documento_id, inicio, secao
), melhores AS (
    SELECT f.documento_id, f.inicio, f.secao, f.forte, n.historico,
           f.pontos * CASE WHEN n.historico THEN 0.80 ELSE 1 END AS pontos,
           row_number() OVER (PARTITION BY f.documento_id ORDER BY f.pontos DESC, inicio) AS por_nota
    FROM fusao f JOIN notas n ON n.id = f.documento_id
), candidatos AS MATERIALIZED (
    SELECT * FROM melhores WHERE por_nota <= 3
    ORDER BY pontos DESC, historico, documento_id, inicio LIMIT 50
), completas AS (
    SELECT documento_id FROM candidatos WHERE por_nota = 1
    ORDER BY pontos DESC, historico, documento_id, inicio LIMIT 3
)
SELECT c.documento_id AS id, c.inicio, t.fim, c.secao, n.titulo, n.historico, n.revisao_atual AS revisao, c.forte,
       r.conteudo
FROM candidatos c
JOIN notas n ON n.id = c.documento_id
JOIN trechos t ON (t.documento_id, t.inicio) = (c.documento_id, c.inicio)
LEFT JOIN revisoes r ON (r.documento_id, r.numero) = (n.id, n.revisao_atual)
  AND c.por_nota = 1 AND c.documento_id IN (SELECT documento_id FROM completas)
ORDER BY c.pontos DESC, c.historico, c.documento_id, c.inicio
