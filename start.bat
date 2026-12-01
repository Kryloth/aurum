@echo off
setlocal
cd /d "%~dp0"
set "ROOT=%~dp0"
set "ROOT=%ROOT:~0,-1%"

if not exist "%ROOT%\backend\.venv\Scripts\python.exe" (
  call :setuppython
  if errorlevel 1 exit /b 1
)

echo Checking the MetaTrader calendar...
pushd "%ROOT%\backend"
"%ROOT%\backend\.venv\Scripts\python.exe" -m goldcore.calendar_setup
if errorlevel 2 (
  popd
  echo.
  pause
  exit /b 1
)
popd

rem The app counts as running only when port 8000 answers /api/status as gold-mcp.
rem Anything else listening on the port blocks the start.
powershell -NoProfile -Command "$listen = Get-NetTCPConnection -LocalPort 8000 -State Listen -ErrorAction SilentlyContinue; try { $r = Invoke-WebRequest -UseBasicParsing http://127.0.0.1:8000/api/status -TimeoutSec 2; if ($r.StatusCode -eq 200 -and $r.Content -like '*gold-mcp*') { exit 0 } } catch { }; if ($listen) { exit 2 } else { exit 3 }"
if not errorlevel 1 (
  echo The app is already running. Opening it.
  start "" http://127.0.0.1:8000/
  exit /b 0
)
if errorlevel 2 if not errorlevel 3 (
  echo Something else is using port 8000, so the app cannot start there.
  echo Stop that program, then run start.bat again.
  pause
  exit /b 1
)

where npm >nul 2>&1
if errorlevel 1 (
  if not exist "%ROOT%\frontend\dist\index.html" (
    echo Node.js is not installed, and the page has not been built yet.
    pause
    exit /b 1
  )
) else (
  pushd "%ROOT%\frontend"
  if not exist "node_modules\" (
    echo Installing the page. This can take a minute.
    call npm install
    if errorlevel 1 (
      echo Installing the page failed.
      popd
      pause
      exit /b 1
    )
  )
  rem Build the page when there is none yet, or when its source changed after the last build.
  powershell -NoProfile -Command "$built='dist\index.html'; if (-not (Test-Path $built)) { exit 1 }; $at=(Get-Item $built).LastWriteTimeUtc; $newer=Get-ChildItem src,index.html,package.json,package-lock.json,vite.config.ts,tsconfig.json -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.LastWriteTimeUtc -gt $at } | Select-Object -First 1; if ($newer) { exit 1 } else { exit 0 }"
  if errorlevel 1 (
    echo Building the page. This can take a minute.
    call npm run build
    if errorlevel 1 (
      if exist "dist\index.html" (
        echo Building the page failed. Starting with the page from the last build.
      ) else (
        echo Building the page failed.
        popd
        pause
        exit /b 1
      )
    )
  )
  popd
)

echo Keep MetaTrader 5 open and logged in.
echo Starting the app. A Gold monitor window will stay open while it runs.
start "Gold monitor" cmd /k "cd /d ""%ROOT%\backend"" && ""%ROOT%\backend\.venv\Scripts\python.exe"" -m uvicorn api.main:app --host 127.0.0.1 --port 8000"

echo Waiting for it to be ready...
set TRIES=0
:wait
set /a TRIES+=1
if %TRIES% GTR 40 (
  echo The app did not start. Read the Gold monitor window for the reason.
  pause
  exit /b 1
)
powershell -NoProfile -Command "try { $r = Invoke-WebRequest -UseBasicParsing http://127.0.0.1:8000/api/status -TimeoutSec 2; if ($r.StatusCode -eq 200 -and $r.Content -like '*gold-mcp*') { exit 0 } exit 1 } catch { exit 1 }"
if errorlevel 1 (
  timeout /t 1 >nul
  goto wait
)

start "" http://127.0.0.1:8000/
echo.
echo The app is open in your browser.
echo Leave the Gold monitor window running. Closing it stops the app.
echo Your trades stay in MetaTrader either way.
timeout /t 5 >nul
exit /b 0

:setuppython
echo Setting up Python. The first time can take a few minutes.
set "PY="
where py >nul 2>&1
if not errorlevel 1 (
  py -3 -c "import sys; raise SystemExit(0 if sys.version_info >= (3, 11) else 1)" >nul 2>&1
  if not errorlevel 1 set "PY=py -3"
)
if not defined PY (
  where python >nul 2>&1
  if not errorlevel 1 (
    python -c "import sys; raise SystemExit(0 if sys.version_info >= (3, 11) else 1)" >nul 2>&1
    if not errorlevel 1 set "PY=python"
  )
)
if not defined PY (
  echo Install Python 3.11 or newer from https://www.python.org/downloads/
  echo On the first screen, tick "Add python.exe to PATH". Then double-click start.bat again.
  pause
  exit /b 1
)
pushd "%ROOT%\backend"
%PY% -m venv .venv
if errorlevel 1 (
  echo Could not create the Python environment.
  popd
  pause
  exit /b 1
)
call .\.venv\Scripts\python.exe -m pip install -e .
if errorlevel 1 (
  echo Installing the Python packages failed.
  popd
  pause
  exit /b 1
)
popd
exit /b 0
