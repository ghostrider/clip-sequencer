@echo off
rem Opens the Windows firewall for the Clip Sequencer's DJ connections (inbound, all network profiles).
rem Run it once by double-clicking; it asks for administrator rights. "open-firewall.cmd remove" takes the rules out,
rem "open-firewall.cmd check" only shows which programs use the DJ ports (no changes, no administrator rights).
rem
rem   UDP 50000-50002  Pro DJ Link (Pioneer players and mixer: keep-alives, beats/positions, status)
rem   UDP 60000-60002  TCNet (PRO DJ LINK Bridge, ShowKontrol)
rem   UDP 65023-65535  TCNet: the sequencer's own unicast port (the first free one)
rem   UDP 51337        StageLinQ discovery (Denon players)
rem   seq-app.exe, seq-app-cli.exe next to this file or on the Desktop: allowed on any port
rem
rem All rules are in the group "Clip Sequencer", so they are easy to find and remove (wf.msc).
setlocal

if /i "%~1"=="check" (
  call :ports
  pause
  exit /b
)

net session >nul 2>&1
if errorlevel 1 (
  echo Asking for administrator rights...
  if "%~1"=="" (
    powershell -NoProfile -Command "Start-Process -Verb RunAs -FilePath '%~f0'"
  ) else (
    powershell -NoProfile -Command "Start-Process -Verb RunAs -FilePath '%~f0' -ArgumentList '%~1'"
  )
  exit /b
)

set GROUP=Clip Sequencer
echo Removing old "%GROUP%" rules...
powershell -NoProfile -Command "Get-NetFirewallRule -Group '%GROUP%' -ErrorAction SilentlyContinue | Remove-NetFirewallRule"
if /i "%~1"=="remove" (
  echo Done: the rules are removed.
  pause
  exit /b
)

echo Adding rules...
call :port "Pro DJ Link (UDP 50000-50002)" 50000-50002
call :port "TCNet (UDP 60000-60002)" 60000-60002
call :port "TCNet unicast (UDP 65023-65535)" 65023-65535
call :port "StageLinQ discovery (UDP 51337)" 51337

for %%D in ("%~dp0" "%USERPROFILE%\Desktop\") do (
  for %%E in (seq-app.exe seq-app-cli.exe) do (
    if exist "%%~D%%E" call :program "%%~D%%E"
  )
)

echo.
powershell -NoProfile -Command "Get-NetFirewallRule -Group '%GROUP%' | Format-Table -AutoSize DisplayName, Enabled, Profile"
call :ports
echo Done. Start the sequencer again if it was running.
pause
exit /b

:ports
rem Which programs listen on the DJ ports. Only one program gets the players' status on UDP 50002: if the
rem PRO DJ LINK Bridge or rekordbox is listed there, close it for "Pro DJ Link direct".
echo.
echo Programs on the DJ ports (UDP):
powershell -NoProfile -Command "Get-NetUDPEndpoint -LocalPort 50000,50001,50002,51337,60000,60001,60002 -ErrorAction SilentlyContinue | Sort-Object LocalPort | Format-Table -AutoSize LocalAddress, LocalPort, @{n='Program';e={(Get-Process -Id $_.OwningProcess -ErrorAction SilentlyContinue).ProcessName}}"
exit /b

:port
powershell -NoProfile -Command "New-NetFirewallRule -Group '%GROUP%' -DisplayName 'Clip Sequencer: %~1' -Direction Inbound -Action Allow -Profile Any -Protocol UDP -LocalPort %~2 | Out-Null"
echo   %~1
exit /b

:program
powershell -NoProfile -Command "New-NetFirewallRule -Group '%GROUP%' -DisplayName 'Clip Sequencer: %~nx1 (%~dp1)' -Direction Inbound -Action Allow -Profile Any -Program '%~1' | Out-Null"
echo   %~1
exit /b
