#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ "$#" = 0 ]; then
    set -- redis api web ingester tuner adsb
fi
for service do
    case "$service" in ""|*[!a-z0-9_-]*) echo "Invalid service name" >&2; exit 1;; esac
    fly config validate --strict -c "fly/$service/fly.toml"
done
for service do
    fly deploy -c "fly/$service/fly.toml"
done
