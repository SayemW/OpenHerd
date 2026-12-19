#!/bin/bash
# A person's own things on a Linux computer with Docker, for OpenHerd to be installed beside and
# removed from again: `openherd uninstall` has to leave them exactly as they were.
#
#   regular-user.sh setup     makes them: containers that run, one with "openherd" in its name;
#                             volumes, networks and images; a shell's startup file, linked from a
#                             folder of their own; a program in ~/.local/bin; Docker's settings
#   regular-user.sh list      lists them, and everything else in Docker and the home folder: what
#                             to compare before OpenHerd came and after it went
#
# Left out of the list: the build cache, which every build shares (~/.docker/buildx is its
# builder's own record of them), and the folders of this CI machine's own programs.
set -euo pipefail

setup() {
    sh "$(dirname "$0")/pull-image.sh" alpine:latest
    docker tag alpine:latest regular-app:latest
    # Names like OpenHerd's, which aren't its own.
    docker network create regular-net
    docker network create openherd-net-mine
    docker volume create regular-data
    docker volume create openherd-home-backup
    docker tag alpine:latest openherd-agent:mine
    docker run -d --name regular-web --network regular-net -v regular-data:/data regular-app:latest sleep infinity
    docker run -d --name openherd-wordmark-db --network openherd-net-mine -v openherd-home-backup:/data \
        alpine:latest sleep infinity
    docker run --name regular-stopped alpine:latest true

    mkdir -p ~/dotfiles ~/.local/bin ~/.docker
    touch ~/.bashrc
    mv ~/.bashrc ~/dotfiles/bashrc
    printf 'export MINE=1\nalias ll="ls -l"\n' >>~/dotfiles/bashrc
    chmod 640 ~/dotfiles/bashrc
    ln -s dotfiles/bashrc ~/.bashrc
    printf '#!/bin/sh\necho mine\n' >~/.local/bin/mine
    chmod 755 ~/.local/bin/mine
    [ -s ~/.docker/config.json ] || printf '{\n\t"auths": {},\n\t"detachKeys": "ctrl-q"\n}\n' >~/.docker/config.json
    # The GitHub CLI, used before: it writes itself an ID the first time.
    gh auth token >/dev/null 2>&1 || true
    docker context create regular --docker host=unix:///var/run/docker.sock >/dev/null
}

list() {
    echo "== containers, with when each started and how often it restarted"
    docker container ls -aq --no-trunc | xargs -r docker container inspect --format \
        '{{.Id}} {{.Name}} {{.Config.Image}} {{.State.Status}} {{.State.Pid}} {{.State.StartedAt}} {{.RestartCount}}' | sort
    echo "== networks"
    docker network ls --no-trunc --format '{{.ID}} {{.Name}} {{.Driver}} {{.Labels}}' | sort
    echo "== volumes"
    docker volume ls --format '{{.Name}} {{.Driver}} {{.Labels}}' | sort
    echo "== images"
    docker image ls -a --no-trunc --format '{{.ID}} {{.Repository}}:{{.Tag}}' | sort
    echo "== Docker's contexts"
    docker context ls --format '{{.Name}} {{.Current}} {{.DockerEndpoint}}' | sort
    cd ~
    local skip=(\( -path ./work -o -path ./actions-runner -o -path ./runners -o -path ./extracted
        -o -path ./.cache -o -path ./.cargo -o -path ./.rustup -o -path ./.docker/buildx \) -prune)
    echo "== the home folder: each thing's kind, permissions, owner, name and what it links to"
    find . "${skip[@]}" -o -printf '%y %m %u:%g %p %l\n' | sort -k 4
    echo "== its files' SHA-256 sums"
    find . "${skip[@]}" -o -type f -print0 | xargs -0 -r sha256sum | sort -k 2
    echo "== ~/.bashrc"
    cat ~/.bashrc
}

"$1"
