#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/common.sh"
require_payload
mkdir -p "$LOGS"
python3 "$(dirname "$0")/experiment-d.py" "${1:-60}" || true
echo "--- d-harness.log ---"; cat "$LOGS/d-harness.log"
echo "--- d-summary.log ---"; cat "$LOGS/d-summary.log"
echo "Experiment D is a PARTIAL/NOT-PASSED gate; see docs/phase-1/experiments/04-framework-bootstrap.md"
