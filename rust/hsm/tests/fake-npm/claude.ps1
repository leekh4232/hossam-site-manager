#!/usr/bin/env pwsh
& node "$PSScriptRoot/fake.js" claude @args
exit $LASTEXITCODE
