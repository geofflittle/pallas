#!/usr/bin/env bash
set -euo pipefail
path=${1:-/tmp/musashi-node.socket}
rm -f "$path"
exec ssh -n -o BatchMode=yes -o ExitOnForwardFailure=yes -o ControlMaster=no -o ControlPath=none -N -L "$path:/opt/musashi/data/node.socket" musashi-aws
