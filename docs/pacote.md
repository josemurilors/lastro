# Pacote: levar conteúdo de um lugar para outro

Um pacote é uma pasta de arquivos Markdown. Serve para trazer notas de fora, levar um grupo de canais para outra instalação e entregar documentação a alguém sem o Lastro. Abre em qualquer editor e no Obsidian. Não substitui a cópia de segurança: não leva histórico, senhas, pessoas nem permissões.

## Formato

```text
guia-da-equipe/
  pacote.json
  usar-ia/                 canal
    como-pedir.md          informação
    como-conferir.md
```

`pacote.json`:

```json
{
  "formato": "lastro-pacote/1",
  "nome": "guia-da-equipe",
  "grupo": "Guia da equipe",
  "canais": [{ "pasta": "usar-ia", "nome": "usar-ia" }],
  "criado_em": "2026-12-30"
}
```

Cada informação começa com um cabeçalho curto e segue em Markdown:

```markdown
---
titulo: Como pedir para uma IA
tipo: doc
revisar_em: 2027-06
---
Texto…
```

- Cabeçalho: só linhas `chave: valor`, sem aninhar. Obrigatório: `titulo`. `tipo` é `doc` (padrão), `runbook` ou `registro`. `revisar_em` é opcional. `descricao` é opcional: uma linha de até 160 bytes, usada pelo [mapa da memória](memoria.md). Chave desconhecida gera aviso, não erro.
- Nomes de pasta e arquivo: minúsculas, números e hífen. A ordem é a de `canais` e, dentro dele, a do nome do arquivo; prefixo como `01-` ordena e não aparece.
- Ligação entre informações: `[[Título]]`.
- O caminho (`usar-ia/como-pedir.md`) mais o `nome` do pacote é a identidade: importar de novo atualiza, não duplica.
- UTF-8, até 256 KB por arquivo e 1.000 arquivos por pacote. Sem link simbólico, caminho absoluto ou `..`.
- Imagem e anexo entram numa versão futura do formato.

## Senhas
- **Nunca saem.** `{{secret:id}}` vira `[senha no cofre: rótulo]`.
- **Nunca entram.** `||valor||` ou linha com cara de senha em claro barra a importação, dizendo arquivo e linha, sem mostrar o valor.

## Exportar
`infra/pacote.sh exportar "<grupo>" <pasta>`, a versão atual de cada informação não arquivada.
- Canal restrito fica de fora e é listado. Só entra com `--com-restritos`.
- Pasta de destino precisa estar vazia. Exportação vai para a auditoria.

## Exportar tudo

Em **Configurações → Exportar tudo**, o ZIP leva a revisão atual das páginas que a sessão consegue ler, com imagens e links relativos. Um token de pessoa precisa de leitura em Humanos e IA. Escrever inclui ler. O ZIP usa até 64 MiB, 10.000 entradas e 45 segundos para ser montado, com até dois downloads simultâneos e um por pessoa. O envio do ZIP tem prazo de 60 segundos.

`infra/pacote.sh exportar-tudo <pasta>` leva o conteúdo dos dois espaços, inclusive canais restritos, e lista seus caminhos em `restritos.txt`. Cada espaço tem pastas de grupo, subgrupo (quando houver) e canal. Os nomes de arquivo têm identificadores para evitar colisões. O título original fica no cabeçalho YAML.

Páginas barradas pelo filtro de senhas, chaves e tokens são omitidas. `avisos.txt` lista o canal, o id e o motivo. Nomes de grupo ou canal barrados são substituídos por nomes neutros. O cabeçalho inclui o título como alias. Links simples para títulos visíveis apontam para o arquivo no Obsidian e voltam à forma original ao importar.

- `infra/pacote.sh exportar-tudo <pasta> --guardar 7` guarda as últimas sete versões datadas. Também aceita destinos `remoto:pasta` do rclone.
- `infra/pacote.sh agendar <pasta> --guardar 7` instala um timer diário do systemd do usuário. Para parar, rode `systemctl --user disable --now lastro-exportar.timer`.
- Em disco local, a versão entra por renomeação após a conferência. Em armazenamento de objetos, a versão está pronta quando aparece o arquivo `.concluida`. A retenção roda após a publicação.
- A exportação contém texto aberto. Mantenha o destino protegido. Ela não substitui a cópia cifrada.

Para importar a árvore, descompacte o ZIP, se for o caso, e rode `infra/pacote.sh importar-tudo <pasta> --aplicar --quem-ve <quem>` com a conta de emergência configurada. A gravação é por grupo. `--quem-ve` define o acesso dos grupos Humanos, inclusive do conteúdo listado como restrito. Autoria, datas, estado e número da revisão no YAML servem de referência. Páginas importadas em IA entram como não revisadas. Senhas referenciadas saem com um marcador genérico.

Para conferir em `local`, entre normalmente e baixe em Configurações. Em `none`, abra a instalação no endereço HTTP de loopback, com a sessão aberta, e repita o download. Compare com a exportação por terminal apenas se a pessoa da sessão tiver acesso a todo o conteúdo.

## Importar
`infra/pacote.sh importar <pasta>` só **mostra** o que faria: novas, atualizadas, iguais, em conflito e barradas. `--aplicar` grava.
- Tudo ou nada: um arquivo barrado impede a gravação inteira. Com `--pular-barradas`, o resto entra e as barradas são listadas (caminho, linha e motivo); a que já tinha sido importada fica como está.
- `--espaco ia` importa no espaço IA, sem `--quem-ve`. O destino é sempre do comando, nunca do pacote. Um pacote já importado num espaço é recusado no outro.
- Mudar só a `descricao` não cria revisão. Tirá-la do arquivo apaga a do Lastro. Informação em conflito não recebe a nova.
- Grupo novo exige dizer quem vê: `--quem-ve todos` ou `--quem-ve "<grupo>"`. O pacote nunca decide permissão.
- Informação que alguém editou no Lastro depois da última importação é **conflito**: não é sobrescrita e aparece na lista.
- O que sumiu do pacote não é arquivado; é listado.
- Sem `--espaco`, entra no espaço Humano, com `liberado_ia` falso, autor da conta que importou, passando pelo mesmo filtro e pela mesma auditoria da tela. Texto de pacote é dado: nada nele é executado.

## De uma pasta de notas
`ferramentas/pasta-para-pacote.py <pasta> <destino vazio> --nome slug --grupo "Nome" [--indice indice.md] [--fora GLOB]...` só lê a origem e monta o pacote; precisa só de Python 3.10+.
- Canal é a pasta do primeiro nível (`geral` para a raiz); título é o caminho sem `.md`; o texto vai byte a byte.
- O índice não vira nota: das linhas `- [[nota]] — texto` saem as descrições.
- Ficam de fora ocultos, links simbólicos, o que não é `.md` e o que passa dos limites (com aviso). O destino é legível só pelo dono; apague depois de importar.

## Aceite
1. Exportar, importar em instalação vazia e exportar de novo dá arquivos idênticos.
2. Importar duas vezes não muda nada na segunda.
3. Edição feita no Lastro não é sobrescrita.
4. Senha cadastrada, chave de formato conhecido, `||valor||` e `Senha: abc` barram tudo, sem o valor na saída nem no log.
5. `..`, link simbólico, arquivo grande demais e JSON inválido são recusados sem gravar nada.
6. Canal restrito não sai sem a opção.
