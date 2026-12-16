#!/bin/bash
# sheet.sh out.png WxH frames... : contact sheet; late frames start their simulation 16 s before
cd "$(dirname "$0")/.."; o=$1; z=$2; shift 2
nice -n 5 python3 make.py still water "$@" --size $z --out $o 2>&1 | grep -v "^water\|^lib" | tail -4
