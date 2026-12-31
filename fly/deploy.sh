#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ "$#" = 0 ]; then
    set -- redis api web ingester tuner
    # Older sites may still have an independently deployed ADS-B worker.
    if [ -f fly/adsb/fly.toml ]; then
        set -- "$@" adsb
    fi
fi
for service do
    case "$service" in ""|*[!a-z0-9_-]*) echo "Invalid service name" >&2; exit 1;; esac
    fly config validate --strict -c "fly/$service/fly.toml"
done
for service do
    if [ "$service" = tuner ]; then
        python3 fly/deploy_tuner.py
    else
        fly deploy -c "fly/$service/fly.toml"
    fi
done
