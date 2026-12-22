@echo off
title Kirim Didynamic ke GitHub
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0kirim-ke-github.ps1" %*
pause
