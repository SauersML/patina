#!/bin/bash
d="$(cd "$(dirname "$0")" && pwd)"
echo '--- go7'; bash $d/go7.sh
echo '--- go8'; bash $d/go8.sh
