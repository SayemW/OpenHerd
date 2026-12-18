#!/bin/sh
# Pulls Docker's official image NAME (debian:stable-slim, say) and tags it NAME here: from Google's
# copy of Docker Hub's images, else from Docker Hub itself, a few times over. CI's machines share
# their addresses, and anonymous pulls from them are turned away now and then (Docker Hub's "429
# Too Many Requests", AWS's copy's "Rate exceeded"). By name, not as Docker's registry mirror:
# Docker 28, on GitHub's Arm machines, is refused ("unauthorized") by Google's copy that way.
#
#   pull-image.sh NAME
set -u

name=$1
for wait in 0 20 60; do
    sleep "$wait"
    for from in "mirror.gcr.io/library/$name" "docker.io/library/$name"; do
        if docker pull -q "$from"; then
            docker tag "$from" "$name"
            exit 0
        fi
    done
done
exit 1
