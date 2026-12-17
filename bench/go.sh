#!/bin/bash
d="$(cd "$(dirname "$0")" && pwd)"
echo '--- go5'; bash $d/go5.sh
echo '--- go6'; bash $d/go6.sh
