#!/bin/sh
# Pulls Docker's official image NAME (debian:stable-slim, say) and tags it NAME here. From AWS's
# copy of Docker Hub's first, which turns CI's anonymous pulls away less often, trying again a
# few times as it too has limits; then from Docker Hub itself.
#
#   pull-image.sh NAME
set -u

name=$1
for from in "public.ecr.aws/docker/library/$name" "docker.io/library/$name"; do
    for wait in 0 20 60; do
        sleep "$wait"
        if docker pull -q "$from"; then
            docker tag "$from" "$name"
            exit 0
        fi
    done
done
exit 1
