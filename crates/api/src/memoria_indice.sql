-- `lembrar` com `indice`: tudo por nota, sem trigramas nem vetores.
-- $3..$4 e $8: fator de S, cobertura e termos mínimos; $5..$6: título raro e cobertura; $7: teto.
WITH notas AS MATERIALIZED (
    SELECT d.id, d.titulo, d.revisao_atual AS revisao,
           nullif(btrim(d.descricao), '') AS descricao,
           lower(unaccent(trim(d.titulo))) ~ '-historico(\.md)?$' AS historico,
           tsvector_to_array(to_tsvector('pt_sem_acento', d.titulo)) AS lista
    FROM documentos d
    JOIN canais c ON c.id = d.canal_id
    JOIN categorias g ON g.id = c.categoria_id
    JOIN revisoes r ON (r.documento_id, r.numero) = (d.id, d.revisao_atual)
    WHERE d.canal_id = ANY($1) AND d.arquivado_em IS NULL
      AND c.arquivado_em IS NULL AND g.arquivada_em IS NULL AND r.expurgada_em IS NULL
), total_notas AS (
    SELECT count(*)::float8 AS n FROM notas
), termos AS (
    SELECT pergunta, termo
    FROM (SELECT DISTINCT lower(unaccent(trim(q))) AS pergunta FROM unnest($2::text[]) p(q)) p
    CROSS JOIN LATERAL (
        SELECT termo FROM unnest(tsvector_to_array(to_tsvector('pt_sem_acento', pergunta))) u(termo)
        LIMIT 48
    ) l
), acertos AS MATERIALIZED (
    SELECT t.pergunta, t.termo, m.documento_id, m.inicio
    FROM notas n
    JOIN memoria_trechos m ON (m.documento_id, m.revisao) = (n.id, n.revisao)
    JOIN termos t ON m.termos @> ARRAY[t.termo]
), no_titulo AS MATERIALIZED (
    SELECT t.pergunta, t.termo, n.id AS documento_id
    FROM termos t JOIN notas n ON n.lista @> ARRAY[t.termo]
), conhecidos AS MATERIALIZED (
    -- Termo que nenhuma nota visível tem não aparece aqui e fica fora da conta.
    SELECT pergunta, termo, count(*) AS notas,
           ln((1 + (SELECT n FROM total_notas)) / (1 + count(*))) AS idf
    FROM (SELECT pergunta, termo, documento_id FROM acertos
          UNION SELECT pergunta, termo, documento_id FROM no_titulo) e
    GROUP BY pergunta, termo
), totais AS (
    SELECT pergunta, sum(idf ORDER BY termo) AS total FROM conhecidos GROUP BY pergunta
), evidencias AS (
    -- Um trecho mais o título; `-1` é o título sozinho.
    SELECT pergunta, documento_id, inicio, termo FROM acertos
    UNION
    SELECT pergunta, documento_id, a.inicio, termo FROM no_titulo
    JOIN (SELECT DISTINCT pergunta, documento_id, inicio FROM acertos) a
      USING (pergunta, documento_id)
    UNION
    SELECT pergunta, documento_id, -1, termo FROM no_titulo
), medidas AS (
    SELECT pergunta, documento_id, sum(k.idf ORDER BY termo) AS s, count(*) AS termos,
           bool_or(x.termo IS NOT NULL AND k.notas <= $5::bigint) AS raro
    FROM evidencias
    JOIN conhecidos k USING (pergunta, termo)
    LEFT JOIN no_titulo x USING (pergunta, documento_id, termo)
    GROUP BY pergunta, documento_id, inicio
), aceitas AS (
    SELECT documento_id, max(s) AS s, max(coalesce(s / nullif(total, 0), 1)) AS cobertura
    FROM medidas JOIN totais USING (pergunta) CROSS JOIN total_notas
    WHERE (s >= $3::float8 * ln(1 + n) AND s >= $4::float8 * total AND termos >= $8::bigint)
       OR (raro AND s >= $6::float8 * total)
    GROUP BY documento_id
)
SELECT n.id, n.titulo, n.descricao, n.revisao, n.historico,
       -- O corpo só serve de resumo a quem não tem descrição.
       CASE WHEN n.descricao IS NULL THEN left(r.conteudo, 2000) ELSE '' END AS conteudo
FROM aceitas a
JOIN notas n ON n.id = a.documento_id
JOIN revisoes r ON (r.documento_id, r.numero) = (n.id, n.revisao)
-- As atuais na frente: o teto não pode trocá-las por históricas.
ORDER BY n.historico, a.s DESC, a.cobertura DESC, n.id
LIMIT $7
