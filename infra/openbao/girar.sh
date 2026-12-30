#!/bin/sh
# Gira a auditoria do cofre dentro do próprio contêiner, sem timer no computador.
#   girar.sh server    sobe o cofre com o vigia
#   girar.sh uma-vez   gira se passou do tamanho e confere o disco
#   girar.sh disco     só confere o disco
# Ao passar de AUDITORIA_GUARDAR arquivos, o mais antigo é apagado.
log=/openbao/logs/auditoria.log
MAXIMO=${AUDITORIA_MAXIMO:-10485760}
GUARDAR=${AUDITORIA_GUARDAR:-10}
INTERVALO=${AUDITORIA_INTERVALO:-60}
MINIMO=${DISCO_MINIMO_KB:-524288}
for n in "$MAXIMO" "$GUARDAR" "$INTERVALO" "$MINIMO"; do
  case $n in '' | *[!0-9]* | 0*) echo "auditoria do cofre: os limites precisam ser inteiros maiores que zero" >&2; exit 2 ;; esac
done

disco() {
  livre=$(df -Pk /openbao/logs | awk 'NR == 2 { print $4 }')
  [ "$livre" -ge "$MINIMO" ] ||
    echo "AVISO: disco quase cheio (${livre} KB livres). Sem onde gravar a auditoria, o cofre para de responder." >&2
}
# Uma rotação por vez: duas juntas poriam dois `mv` sobre o mesmo `.1`, e um arquivo sumiria.
# O nome da trava não começa como o do log, para não entrar na limpeza.
girar() (
  flock 9
  [ -f "$log" ] && [ "$(stat -c %s "$log")" -ge "$MAXIMO" ] || exit 0
  i=$GUARDAR
  # Inclui sobras de um limite maior usado antes.
  for velho in "$log".*; do
    [ "${velho##*.}" -lt "$GUARDAR" ] 2> /dev/null || rm -f "$velho"
  done
  while [ "$i" -gt 1 ]; do
    [ ! -f "$log.$((i - 1))" ] || mv "$log.$((i - 1))" "$log.$i"
    i=$((i - 1))
  done
  # Até o HUP o cofre continua escrevendo no arquivo renomeado: nada se perde. O PID 1 é o
  # dumb-init da imagem, que repassa o sinal.
  mv "$log" "$log.1" && kill -HUP 1
  echo "auditoria do cofre girada" >&2
) 9> /openbao/logs/giro.trava

case ${1-} in
  server)
    (
      voltas=0
      while sleep "$INTERVALO"; do
        girar
        # O aviso repete de hora em hora, não a cada volta.
        [ $((voltas % (3600 / INTERVALO + 1))) != 0 ] || disco
        voltas=$((voltas + 1))
      done
    ) &
    exec docker-entrypoint.sh server
    ;;
  uma-vez) girar && disco ;;
  disco) disco ;;
  *) echo "uso: girar.sh server | uma-vez | disco" >&2; exit 2 ;;
esac
