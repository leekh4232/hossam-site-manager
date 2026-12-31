#!/usr/bin/env pwsh
& node "$PSScriptRoot/fake.js" codex @args
exit $LASTEXITCODE
