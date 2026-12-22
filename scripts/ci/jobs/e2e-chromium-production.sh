#!/usr/bin/env bash
exec "$(dirname "$0")/../e2e-run-shard.sh" production "$@"
