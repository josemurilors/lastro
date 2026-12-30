-- Dados inventados para as capturas: 40 canais em 4 grupos e algumas informações.
INSERT INTO usuarios (guid_ad, login, nome, tipo) VALUES
  ('11111111-1111-1111-1111-111111111111', 'mferreira', 'Marina Ferreira', 'pessoa'),
  ('22222222-2222-2222-2222-222222222222', 'rcosta', 'Rafael Costa', 'pessoa');

INSERT INTO categorias (nome, ordem) VALUES ('Redes', 1), ('Suporte', 2), ('Sistemas', 3);
INSERT INTO equipes (nome) VALUES ('lastro-sistemas'), ('lastro-direcao'), ('lastro-redes');
INSERT INTO acessos (categoria_id, todos, nivel) SELECT id, true, 2 FROM categorias WHERE nome IN ('Redes', 'Suporte');
INSERT INTO acessos (categoria_id, equipe_id, nivel)
SELECT c.id, e.id, 2 FROM categorias c, equipes e WHERE c.nome = 'Sistemas' AND e.nome = 'lastro-sistemas';

INSERT INTO canais (categoria_id, nome, ordem)
SELECT c.id, v.nome, v.ordem::int
FROM categorias c JOIN (
  SELECT g, nome, ordem FROM (VALUES
    ('Geral', ARRAY['avisos','plantão','compras','inventário','fornecedores','contratos','dúvidas','mudanças']),
    ('Redes', ARRAY['switches','roteadores','vlans','wifi','cabeamento','firewall','vpn','dns','links','telefonia']),
    ('Suporte', ARRAY['impressoras','estações','contas','e-mail','periféricos','laboratórios','salas','projetores','chamados','garantias']),
    ('Sistemas', ARRAY['servidores','backup','banco-de-dados','monitoramento','certificados','licenças','virtualização','armazenamento','atualizações','integrações'])
  ) AS t(g, nomes), unnest(t.nomes) WITH ORDINALITY AS u(nome, ordem)
) v ON v.g = c.nome;

CREATE FUNCTION pg_temp.registrar(canal text, quem text, quando interval, titulo text, conteudo text) RETURNS void LANGUAGE sql AS $$
  INSERT INTO documentos (canal_id, tipo, criado_por, criado_em)
  SELECT c.id, 'registro', u.id, now() - quando FROM canais c, usuarios u WHERE c.nome = canal AND u.login = quem;
  INSERT INTO revisoes (documento_id, numero, base_numero, autor_id, titulo, conteudo, resumo, linhas_mais)
  SELECT currval('documentos_id_seq'), 1, 0, u.id, titulo, conteudo, '', 1 FROM usuarios u WHERE u.login = quem;
$$;

SELECT pg_temp.registrar('switches', 'mferreira', '3 days', 'Reinício do switch do bloco B',
  E'## Antes\n\n- Avisar o plantão.\n- Conferir o [[Mapa de VLANs]].\n\n## Passos\n\n1. Salvar a configuração.\n2. Reiniciar pela porta de console.\n3. Testar a VLAN 20.\n\n```sh\nshow interfaces status\n```\n');
SELECT pg_temp.registrar('switches', 'rcosta', '1 day', 'Mapa de VLANs', E'VLAN 10: administração\nVLAN 20: laboratórios\nVLAN 30: visitantes');
SELECT pg_temp.registrar('switches', 'mferreira', '2 hours', 'Porta 12 com perda de pacotes',
  E'Cabo trocado; acompanhar até amanhã.\n\nPatrimônio: 004512\nRack: B2\nPorta: 12');
SELECT pg_temp.registrar('mudanças', 'mferreira', '5 days', 'Resumo das quedas de energia', 'Três quedas no trimestre; o nobreak da sala segurou duas.');

SELECT definir_usuario_ativo(id, false, 'dado de teste') FROM usuarios WHERE login = 'rcosta';
