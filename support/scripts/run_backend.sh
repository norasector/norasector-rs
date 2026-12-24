#!/bin/bash

set -eo pipefail
APP_MODE="${APP_MODE:-home}"

if [[ "$APP_MODE" == "ingester" || "$APP_MODE" == "home" ]] && [ -n "$WG_PRIVATE_KEY" ]; then
    echo "Configuring WireGuard..."
    ip link add dev wg0 type wireguard
    ip address add 10.100.0.1/24 dev wg0

    # Write config to a temp file (wg setconf requires a file, not stdin)
    WG_CONF=$(mktemp)
    trap 'rm -f "$WG_CONF"' EXIT
    cat > "$WG_CONF" <<EOF
[Interface]
PrivateKey = ${WG_PRIVATE_KEY}
ListenPort = 51820

[Peer]
PublicKey = ${WG_PEER_PUBKEY:?WG_PEER_PUBKEY secret is required}
AllowedIPs = 10.100.0.2/32
EOF

    if [ -n "$WG_PEER2_PUBKEY" ]; then
        cat >> "$WG_CONF" <<EOF

[Peer]
PublicKey = $WG_PEER2_PUBKEY
AllowedIPs = 10.100.0.3/32
EOF
    fi

    wg setconf wg0 "$WG_CONF"
    rm -f "$WG_CONF"
    trap - EXIT
    unset WG_PRIVATE_KEY
    ip link set up dev wg0
    echo "WireGuard up: $(wg show wg0 | head -1)"
fi

if [ "$(id -u)" = 0 ]; then
    exec setpriv --reuid=10001 --regid=10001 --clear-groups norasector "$@"
fi
exec norasector "$@"
