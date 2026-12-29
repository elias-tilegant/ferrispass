#!/usr/bin/env bash
# Runs a command that gets no network, for builds: every crate is there after
# scripts/fetch-crates.sh, and what a build script would get from elsewhere is
# held by no lock.
#
#   scripts/without-network.sh cargo build --locked
#
# macOS refuses every connection to an address, this Mac included, and cargo is
# told to stay offline, so that it says which crate is missing.
#
# Apple calls sandbox-exec deprecated. If a later macOS lacks it, or no longer
# follows the rule, this script stops with an error and the command does not
# run. Then it needs another way to keep the network off, not a build without.

set -euo pipefail

if [ $# -eq 0 ]; then
    echo "usage: scripts/without-network.sh <command> [arguments]" >&2
    exit 2
fi

NO_NETWORK='(version 1)(allow default)(deny network-outbound (remote ip))'

# Tried before each run: a connection, here to this Mac, has to be refused.
refused=0
sandbox-exec -p "${NO_NETWORK}" python3 -I -c '
import socket, sys
server = socket.socket()
server.bind(("127.0.0.1", 0))
server.listen()
try:
    socket.create_connection(server.getsockname(), 2)
except PermissionError:
    sys.exit(42)' || refused=$?
if [ "${refused}" -ne 42 ]; then
    echo "✗ sandbox-exec does not keep the network off (${refused}), so nothing was run" >&2
    exit 1
fi

CARGO_NET_OFFLINE=true exec sandbox-exec -p "${NO_NETWORK}" "$@"
