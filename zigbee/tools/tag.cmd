@echo off
rem Runs tag.py with the Python from .venv in this folder, or with the system one.
if exist "%~dp0.venv\Scripts\python.exe" (
  "%~dp0.venv\Scripts\python.exe" "%~dp0tag.py" %*
) else (
  py "%~dp0tag.py" %*
)
