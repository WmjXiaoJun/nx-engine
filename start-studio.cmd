@echo off
rem Double-click launcher for NX Studio (calls start-studio.ps1 next to this file).
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0start-studio.ps1" %*
