#!/bin/sh
# Instala ou atualiza o Baiacu NFS-e Server no Docker, nesta pasta:
#
#   tar -xzf Baiacu-NFS-e-Server-<versão>-linux-<arquitetura>.tar.gz
#   sh instalar.sh
#
# Na primeira vez, cria a pasta dados e mostra como fazer a primeira configuração. Numa
# atualização (o mesmo comando com o pacote da versão nova), a pasta dados é mantida.
set -eu

cd "$(dirname "$0")"

erro() {
    printf '\nErro: %s\n' "$1" >&2
    exit 1
}

# Docker direto ou, se o usuário não estiver no grupo docker, com sudo.
if docker info >/dev/null 2>&1; then
    DOCKER="docker"
elif command -v sudo >/dev/null 2>&1 && sudo docker info >/dev/null 2>&1; then
    DOCKER="sudo docker"
else
    erro "o Docker não está instalado ou não está rodando neste servidor."
fi
$DOCKER compose version >/dev/null 2>&1 || erro "falta o Docker Compose (plugin 'docker compose')."
[ -f compose.yaml ] || erro "o compose.yaml não está nesta pasta. Extraia o pacote aqui de novo."

case "$(uname -m)" in
    x86_64 | amd64) MAQUINA=amd64 ;;
    aarch64 | arm64) MAQUINA=arm64 ;;
    *) MAQUINA=$(uname -m) ;;
esac

# A imagem que veio no pacote (some depois de carregada, para não ocupar espaço).
IMAGEM=""
for arquivo in baiacu-nfse-server-*.tar; do
    [ -f "$arquivo" ] && IMAGEM="$arquivo"
done
if [ -n "$IMAGEM" ]; then
    case "$IMAGEM" in
        *-"$MAQUINA".tar) ;;
        *) erro "este pacote é de outro tipo de processador; este servidor é $MAQUINA. Baixe o Baiacu-NFS-e-Server-<versão>-linux-$MAQUINA.tar.gz." ;;
    esac
elif ! $DOCKER image inspect baiacu-nfse-server:latest >/dev/null 2>&1; then
    erro "a imagem não está nesta pasta. Extraia o pacote aqui de novo."
fi

# A pasta dados é do usuário do contêiner (10001): configuração, database, logs e backups.
# Conferida antes de carregar a imagem, para não trocar a versão de um servidor que não vai subir.
como_root() {
    if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi
}
if [ -d dados ]; then
    PRIMEIRA=0
    if [ "$(stat -c %u dados)" != 10001 ]; then
        if [ -z "$(ls -A dados 2>/dev/null)" ]; then
            como_root chown 10001:10001 dados
            como_root chmod 0700 dados
        else
            erro "a pasta dados não é do usuário do contêiner (10001). Confira o que há nela e rode: sudo chown -R 10001:10001 dados"
        fi
    fi
    echo "A pasta dados já existe: os dados são mantidos."
else
    PRIMEIRA=1
    como_root install -d -m 0700 -o 10001 -g 10001 dados || erro "não foi possível criar a pasta dados."
fi

if [ -n "$IMAGEM" ]; then
    echo "Carregando a imagem do Baiacu NFS-e Server..."
    $DOCKER load -i "$IMAGEM"
    rm -f "$IMAGEM" 2>/dev/null || true
fi

echo "Iniciando o servidor..."
$DOCKER compose up -d

# O servidor escreve no log como chegar ao painel (na primeira vez, com o código de instalação).
LINHAS=""
tentativas=0
while [ $tentativas -lt 30 ]; do
    LINHAS=$($DOCKER compose logs --no-color baiacu 2>/dev/null | grep -E "Primeira configuração|Painel Servidor:|Baiacu Cliente WEB:|Porta WEB:|Configure pelo terminal" | sed 's/^[^|]*| //' || true)
    [ -n "$LINHAS" ] && break
    tentativas=$((tentativas + 1))
    sleep 1
done
VERSAO=$($DOCKER compose exec -T baiacu /opt/baiacu/baiacu-servidor --version 2>/dev/null || true)

echo
if [ "$PRIMEIRA" = 1 ]; then
    echo "${VERSAO:-Baiacu NFS-e Server} instalado."
else
    echo "${VERSAO:-Baiacu NFS-e Server} atualizado. Os computadores precisam conectar de novo."
fi
[ -n "$LINHAS" ] && printf '%s\n' "$LINHAS"
echo
echo "Painel de terminal:  $DOCKER compose exec baiacu baiacu-painel"
echo "Painel Servidor pelo navegador de outro computador: ssh -N -L 8444:127.0.0.1:8444 usuário@este-servidor"
if [ "$PRIMEIRA" = 1 ]; then
    echo "Na primeira configuração (pelo terminal, sem código), crie o database e a conta MASTER, e guarde a senha mestra."
fi
