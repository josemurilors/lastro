-- Deadlock entre o expurgo e quem grava um [[link]] para a página expurgada: quem grava tem a
-- auditoria e a chave estrangeira de `links.destino_id` pede `FOR KEY SHARE` na página ligada; o
-- expurgo a travava com `FOR UPDATE` e depois pedia a auditoria. Ele não apaga nem muda a chave do
-- documento: `FOR NO KEY UPDATE` segue barrando quem grava a mesma página, sem barrar o link.
-- Só muda a trava; `CREATE OR REPLACE` mantém dono e privilégios.
CREATE OR REPLACE FUNCTION expurgar_revisoes(p_doc bigint, p_de integer, p_ate integer, p_ator bigint, p_motivo text)
RETURNS integer
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
  atual integer;
  total integer;
BEGIN
  SELECT revisao_atual INTO atual FROM documentos WHERE id = p_doc FOR NO KEY UPDATE;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'documento % não existe', p_doc USING ERRCODE = 'DT404';
  END IF;
  IF atual BETWEEN p_de AND p_ate THEN
    RAISE EXCEPTION 'a revisão atual não pode ser expurgada' USING ERRCODE = 'DT423';
  END IF;
  UPDATE revisoes SET
    titulo = '[expurgado]', conteudo = '[expurgado]', resumo = '[expurgado]',
    sal = NULL, expurgada_em = now()
  WHERE documento_id = p_doc AND numero BETWEEN p_de AND p_ate;
  GET DIAGNOSTICS total = ROW_COUNT;
  PERFORM auditar(p_ator, 'revisoes.expurgadas', 'documento:' || p_doc,
    jsonb_build_object('de', p_de, 'ate', p_ate, 'total', total, 'motivo', p_motivo));
  RETURN total;
END $$;
