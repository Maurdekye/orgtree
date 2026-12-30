!ifdef ORGTREE_DEFINE_UNINSTALL_GUARD
  !undef ORGTREE_DEFINE_UNINSTALL_GUARD
  # Replaces electron-builder's stock `!macro uninstallOldVersion` right before
  # `installSection.nsh:52-58` runs, via `!macroundef` + self-include from
  # `customCheckAppRunning`. `SHELL_CONTEXT` keeps the exact stock call.
  # `HKEY_CURRENT_USER` (only expanded inside `${if} $installMode == "all"`)
  # is skipped whenever alternate-admin UAC is active (so the approving
  # administrator's separate per-user install is preserved) or when the
  # invoking user had no per-user installation recorded in outer preInit.
  # ClearErrors + $R0=0 run AFTER OrgLog so an unwritable installer log cannot
  # leave a stale NSIS error flag for `customUnInstallCheckCurrentUser`.
  !macro uninstallOldVersion ROOT_KEY
    !if "${ROOT_KEY}" == "HKEY_CURRENT_USER"
      ${if} $OrgPrevPerUserAltAdmin == "1"
        !insertmacro OrgLog "prev-peruser-skip-admin-hkcu" "skipping stock HKEY_CURRENT_USER uninstall under alternate-admin UAC to preserve the approving administrator's separate per-user install"
        ClearErrors
        Push 0
        Pop $R0
      ${elseif} $OrgPrevPerUserDir == ""
        !insertmacro OrgLog "prev-peruser-skip-empty-hkcu" "skipping stock HKEY_CURRENT_USER uninstall because no per-user installation was recorded for the invoking user"
        ClearErrors
        Push 0
        Pop $R0
      ${else}
        Push "${ROOT_KEY}"
        Call uninstallOldVersion
      ${endif}
    !else
      Push "${ROOT_KEY}"
      Call uninstallOldVersion
    !endif
  !macroend
!else
# No task operation in customInit: mode and final directory are not selected.
# ORGTREE_DEV_CHANNEL (defined by installer-dev.nsh for `npm run package:dev`)
# builds the same installer for the side-by-side development identity, with the
# all-users scope refused outright: that scope is where the published install's
# boot-engine task and HKLM uninstall entry live, and a development build must
# not be able to touch either.
!include "StrFunc.nsh"
!include "getProcessInfo.nsh"
Var pid
# ⚠ DECLARED HERE, AT TOP LEVEL, AND THE POSITION IS THE WHOLE POINT. These back
# the OrgLog macro below. They used to be declared inside `customHeader`, which
# electron-builder expands AFTER `customWelcomePage` — so the first OrgLog
# expansion reached StrCpy before the names existed, and NSIS read the undeclared
# long name as a built-in short variable plus trailing text and refused the whole
# compile with "Usage: StrCpy $(user_var: output) str [maxlen] [startoffset]".
# A Var must be declared before the first expansion that assigns it, not merely
# before the function that reads it. Keep these above every macro definition.
!ifndef BUILD_UNINSTALLER
  Var OrgLogPath
  Var OrgLogStage
  Var OrgLogDetail
  !ifndef ORGTREE_DEV_CHANNEL
    Var OrgBootPending
    Var OrgBootAction
    Var OrgPrevPerUserDir
    Var OrgPrevPerUserExe
    Var OrgPrevPerUserUninstall
    Var OrgPrevPerUserAltAdmin
    Var OrgInnerSid
    !define MUI_CUSTOMFUNCTION_ABORT orgtreeRestoreBootTasks
  !endif
!endif
# The dev channel compiles out the preInit SID probe — this instantiation's
# only caller — and NSIS treats the resulting unreferenced function as an
# error, so the instantiation goes with it.
!ifndef BUILD_UNINSTALLER
!ifndef ORGTREE_DEV_CHANNEL
  ${StrTrimNewLines}
!endif
!endif

# Testable on its own (tools/test-dev-installer-guard.mjs drives it through a
# compiled fixture): quits with exit code 2 whenever the all-users mode was
# selected, before any section that could touch machine state runs.
!macro orgtreeDevScopeGuard
  ${if} $installMode == "all"
    MessageBox MB_OK|MB_ICONSTOP "This private build installs per-user only.$\r$\nRun Setup again and choose to install it only for yourself." /SD IDOK
    SetErrorLevel 2
    Quit
  ${endif}
!macroend

!macro BootHelpers
  InitPluginsDir
  File /oname=$PLUGINSDIR\boot-engine-task.ps1 "${PROJECT_DIR}\tools\boot-engine-task.ps1"
  File /oname=$PLUGINSDIR\register-boot-engine.ps1 "${PROJECT_DIR}\tools\register-boot-engine.ps1"
  File /oname=$PLUGINSDIR\unregister-boot-engine.ps1 "${PROJECT_DIR}\tools\unregister-boot-engine.ps1"
!macroend
!macro OrgQuit
  # Quit does not invoke .onGUIEnd in a silent installer. Explicit exits
  # after Prepare must restore pending tasks before terminating instead of
  # relying on GUI callbacks. Per-user/committed exits are no-ops here.
  !ifndef BUILD_UNINSTALLER
    !ifndef ORGTREE_DEV_CHANNEL
      Call orgtreeRestoreBootTasks
    !endif
  !endif
  Quit
!macroend
!macro BootResult
  Pop $0
  Pop $1
  !ifndef BUILD_UNINSTALLER
    !ifndef ORGTREE_DEV_CHANNEL
      # nsExec also captures stderr. Keep a bounded durable result, including
      # under /S where a MessageBox is answered silently and leaves no trace.
      StrCpy $1 $1 640
      !insertmacro OrgLog "boot-result" "action=$OrgBootAction; exit=$0; $1"
    !endif
  !endif
  ${if} $0 != 0
    DetailPrint "Boot engine operation failed: $1"
    !ifndef BUILD_UNINSTALLER
      !ifndef ORGTREE_DEV_CHANNEL
        Call orgtreeRestoreBootTasks
      !endif
    !endif
    MessageBox MB_OK|MB_ICONSTOP "Orgtree could not complete the boot engine operation.$\r$\n$1$\r$\nSetup will stop; boot startup has not been confirmed." /SD IDOK
    SetErrorLevel 2
    Quit
  ${endif}
!macroend
!macro preInit
  # Dev channel: no boot task will ever be registered, so the operator-SID
  # probe below has nothing to feed and is skipped.
  !ifndef BUILD_UNINSTALLER
    # ⚠ THE FIRST LOG LINE IS WRITTEN HERE, AND THE POSITION IS THE POINT. This
    # is the earliest code in the run: everything that can quit, be refused, or
    # be declined happens after it. A log whose first entry came later would be
    # empty for exactly the failures it exists to explain.
    #
    # The received command line is recorded verbatim because it is the one fact
    # nobody could reconstruct afterwards — the field incident turned on which
    # arguments reached the installer, and the only record of them was the
    # application's own guess at what it had sent.
    ${StdUtils.GetAllParameters} $R0 "0"
    !insertmacro OrgLog "init" "setup=$EXEPATH"
    !insertmacro OrgLog "init-cmdline" "$R0"
    ${if} ${UAC_IsInnerInstance}
      !insertmacro OrgLog "init-elevated-instance" "this process IS the elevated inner instance"
    ${else}
      ${if} ${UAC_IsAdmin}
        !insertmacro OrgLog "init-rights" "started WITH administrator rights"
      ${else}
        !insertmacro OrgLog "init-rights" "started WITHOUT administrator rights"
      ${endif}
    ${endif}
    # The upgrade page runs before install sections, so its graceful process
    # helper must be available before the first page is shown. File extracts
    # only to NSIS's private temporary plugin directory.
    InitPluginsDir
    File /oname=$PLUGINSDIR\installer-upgrade.ps1 "${PROJECT_DIR}\tools\installer-upgrade.ps1"
    # The upgrade-only relaunch helper is not staged here: it is the installed
    # application's own orgtree-installer-relaunch.exe, a GUI-subsystem image
    # under $INSTDIR, launched under the original user token after the files
    # are extracted — see orgtreeDispatchUpgradeRelaunch.

    # An elevated inner instance is a BRAND NEW installer process. It re-runs
    # onInit and every page from the beginning and knows nothing about the
    # choice the user already made in the outer one, so without this it would
    # present the whole wizard a second time and ask again for a decision that
    # has already been taken. Carrying the selection across is what makes an
    # elevated upgrade look like one continuous installer: the user picks
    # Upgrade, approves the prompt, and the next thing they see is Installing.
    #
    # UAC_AsUser_GetGlobalVar reads the OUTER instance's live value, and the
    # outer instance is blocked inside UAC::_ for as long as we run, so these
    # values cannot change underneath us while they are being read.
    #
    # This is also why customInit gates silence on ${orgtreeOriginalIsUpdated}
    # and not on the redefined ${isUpdated}: after this inheritance the inner
    # instance satisfies the redefined predicate, and keying `SetSilent silent`
    # off it left the elevated child with no window at all. See customInit.
    ${if} ${UAC_IsInnerInstance}
      !insertmacro UAC_AsUser_GetGlobalVar $OrgUpgradeSelected
      !insertmacro UAC_AsUser_GetGlobalVar $OrgUpgradeChoice
      !insertmacro UAC_AsUser_GetGlobalVar $OrgUpgradeAvailable
      !insertmacro UAC_AsUser_GetGlobalVar $OrgUpgradeInstallMode
      !insertmacro UAC_AsUser_GetGlobalVar $OrgUpgradeInstallDir
      !insertmacro UAC_AsUser_GetGlobalVar $OrgUpgradeExe
      !ifndef HIDE_RUN_AFTER_FINISH
      !insertmacro UAC_AsUser_GetGlobalVar $OrgUpgradeRelaunchDir
      !insertmacro UAC_AsUser_GetGlobalVar $OrgUpgradeRelaunchPrepared
      # The launch identity is INHERITED, never re-derived: the inner instance
      # is a different process with a different process id, and two identities
      # for one update would mean both parties could "own" the launch.
      !insertmacro UAC_AsUser_GetGlobalVar $OrgUpgradeRelaunchClaim
      !endif
    ${endif}
  !ifndef ORGTREE_DEV_CHANNEL
    File /oname=$PLUGINSDIR\update-peruser-run-entry.ps1 "${PROJECT_DIR}\tools\update-peruser-run-entry.ps1"
    ${if} ${UAC_IsInnerInstance}
      !insertmacro UAC_AsUser_GetGlobalVar $BootOperatorSid
      !insertmacro UAC_AsUser_GetGlobalVar $OrgPrevPerUserDir
      !insertmacro UAC_AsUser_GetGlobalVar $OrgPrevPerUserExe
      !insertmacro UAC_AsUser_GetGlobalVar $OrgPrevPerUserUninstall
    ${else}
      # Actual process token, not inherited USERNAME/USERDOMAIN environment.
      nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "[Console]::Write([Security.Principal.WindowsIdentity]::GetCurrent().User.Value)"'
      Pop $0
      Pop $BootOperatorSid
      ${StrTrimNewLines} $BootOperatorSid $BootOperatorSid
      ${if} $0 != 0
        StrCpy $BootOperatorSid ""
      ${endif}
      Call orgtreeCapturePrevPerUser
      ${if} $OrgPrevPerUserDir != ""
        !insertmacro OrgLog "prev-peruser" "dir=[$OrgPrevPerUserDir]; uninstaller=[$OrgPrevPerUserUninstall]"
      ${endif}
    ${endif}
  !endif
  !endif
!macroend
# The stock electron-builder running-app include sends a friendly close first,
# then force-kills after its retry budget. The release installer must use the
# app's explicit second-instance control request instead and never kill either
# the desktop or its engine from the installer.
!ifndef BUILD_UNINSTALLER
Var OrgUpgradeAvailable
Var OrgUpgradeCandidateCount
Var OrgUpgradeChoice
Var OrgUpgradeSelected
Var OrgUpgradeInstallDir
Var OrgUpgradeInstallMode
Var OrgUpgradeRegistryRoot
Var OrgUpgradeExe
Var OrgUpgradeElevateAttempts
Var OrgUpgradeProbeValid
Var OrgUpgradeProbeDir
Var OrgUpgradeProbeMode
Var OrgUpgradeProbeRoot
Var OrgUpgradeProbeDisplay
Var OrgUpgradeProbeVersion
Var OrgUpgradeProbeUninstall
Var OrgUpgradeProbeIcon
Var OrgtreeUpgradePage
Var OrgUpgradePageLabel
Var OrgUpgradePathLabel
Var OrgUpgradeScopeLabel
Var OrgUpgradeButton
Var OrgUpgradeAdvancedButton
!ifndef HIDE_RUN_AFTER_FINISH
Var OrgUpgradeLaunchOwned
Var OrgUpgradeRelaunchAcknowledged
Var OrgUpgradeRelaunchClaim
Var OrgUpgradeRelaunchArgs
Var OrgUpgradeRelaunchDir
Var OrgUpgradeRelaunchHost
Var OrgUpgradeRelaunchReadyMarker
Var OrgUpgradeRelaunchPrepared
Var OrgUpgradeRelaunchReady
Var OrgUpgradeRelaunchScheduled
!endif
# " -BootManaged" for an all-users upgrade: the close helper then leaves the
# background engine's tree to the boot preflight's Prepare, which stops it.
Var OrgUpgradeBootFlag
!endif

# Snapshot the generated update predicate before the assisted installer
# redefines `isUpdated` for the manual Upgrade choice below. The snapshot is
# only expanded inside customInit, after electron-builder has added its NSIS
# plugin directory; expanding `_isUpdated` while this custom include is parsed
# would run before StdUtils.dll is available.
#
# Defined for the uninstaller build too. `isUpdated` is generated for both
# builds (electron-builder's own uninstaller.nsh tests it), only the
# redefinition below is installer-only, and customInit now needs the snapshot
# on every path rather than only where the redefinition exists.
!define orgtreeOriginalIsUpdated `${isUpdated}`

!macro orgtreeUpgradeFunctions
Function orgtreeProbeUpgradeInstall
  Pop $0
  StrCpy $OrgUpgradeProbeValid "0"
  StrCpy $OrgUpgradeProbeDir ""
  StrCpy $OrgUpgradeProbeMode ""
  StrCpy $OrgUpgradeProbeRoot $0

  # The key itself is the application identity. Every additional value below
  # must agree with it before this installation can become an Upgrade target.
  ${if} $0 == "HKCU"
    ReadRegStr $OrgUpgradeProbeDisplay HKCU "${UNINSTALL_REGISTRY_KEY}" DisplayName
    # electron-builder stores InstallLocation on its application key, not on
    # the Add/Remove Programs key. Read the path from that authoritative
    # application record and keep the uninstall record for identity/version
    # checks below.
    ReadRegStr $OrgUpgradeProbeDir HKCU "${INSTALL_REGISTRY_KEY}" InstallLocation
    ReadRegStr $OrgUpgradeProbeVersion HKCU "${UNINSTALL_REGISTRY_KEY}" DisplayVersion
    ReadRegStr $OrgUpgradeProbeUninstall HKCU "${UNINSTALL_REGISTRY_KEY}" UninstallString
    ReadRegStr $OrgUpgradeProbeIcon HKCU "${UNINSTALL_REGISTRY_KEY}" DisplayIcon
    ReadRegStr $1 HKCU "${UNINSTALL_REGISTRY_KEY}" OrgtreeUpgradeMetadata
    ReadRegStr $2 HKCU "${INSTALL_REGISTRY_KEY}" OrgtreeUpgradeMetadata
    StrCpy $OrgUpgradeProbeMode "CurrentUser"
  ${else}
    ReadRegStr $OrgUpgradeProbeDisplay HKLM "${UNINSTALL_REGISTRY_KEY}" DisplayName
    ReadRegStr $OrgUpgradeProbeDir HKLM "${INSTALL_REGISTRY_KEY}" InstallLocation
    ReadRegStr $OrgUpgradeProbeVersion HKLM "${UNINSTALL_REGISTRY_KEY}" DisplayVersion
    ReadRegStr $OrgUpgradeProbeUninstall HKLM "${UNINSTALL_REGISTRY_KEY}" UninstallString
    ReadRegStr $OrgUpgradeProbeIcon HKLM "${UNINSTALL_REGISTRY_KEY}" DisplayIcon
    ReadRegStr $1 HKLM "${UNINSTALL_REGISTRY_KEY}" OrgtreeUpgradeMetadata
    ReadRegStr $2 HKLM "${INSTALL_REGISTRY_KEY}" OrgtreeUpgradeMetadata
    StrCpy $OrgUpgradeProbeMode "all"
  ${endif}

  # The generated uninstall DisplayName includes the installed version by
  # default, so validate the stable product prefix rather than this new
  # installer version. The exact uninstall registry key above still binds the
  # record to Orgtree's application identity.
  StrLen $6 "${PRODUCT_NAME}"
  StrCpy $7 $OrgUpgradeProbeDisplay $6
  ${if} $7 != "${PRODUCT_NAME}"
    Goto orgtreeProbeUpgradeInstallInvalid
  ${endif}
  StrLen $7 $OrgUpgradeProbeDisplay
  ${if} $7 > $6
    StrCpy $7 $OrgUpgradeProbeDisplay 1 $6
    ${if} $7 != " "
      Goto orgtreeProbeUpgradeInstallInvalid
    ${endif}
  ${endif}
  ${if} $OrgUpgradeProbeDir == ""
    Goto orgtreeProbeUpgradeInstallInvalid
  ${endif}
  ${if} $OrgUpgradeProbeVersion == ""
    Goto orgtreeProbeUpgradeInstallInvalid
  ${endif}
  ${if} $OrgUpgradeProbeUninstall == ""
    Goto orgtreeProbeUpgradeInstallInvalid
  ${endif}
  ${if} $OrgUpgradeProbeIcon == ""
    Goto orgtreeProbeUpgradeInstallInvalid
  ${endif}
  ${if} $1 != "1"
    # Older V2 installs lack this marker and deliberately fall back to the
    # ordinary full setup flow rather than guessing their compatibility.
    Goto orgtreeProbeUpgradeInstallInvalid
  ${endif}
  ${if} $2 != "1"
    Goto orgtreeProbeUpgradeInstallInvalid
  ${endif}

  GetFullPathName $4 $OrgUpgradeProbeDir
  IfFileExists "$4\${APP_EXECUTABLE_FILENAME}" 0 orgtreeProbeUpgradeInstallInvalid
  IfFileExists "$4\${UNINSTALL_FILENAME}" 0 orgtreeProbeUpgradeInstallInvalid
  StrCpy $OrgUpgradeProbeDir $4
  StrCpy $OrgUpgradeProbeValid "1"
  Return

orgtreeProbeUpgradeInstallInvalid:
  StrCpy $OrgUpgradeProbeValid "0"
FunctionEnd

Function orgtreeDetectUpgradeInstall
  StrCpy $OrgUpgradeAvailable "0"
  StrCpy $OrgUpgradeCandidateCount "0"
  StrCpy $OrgUpgradeInstallDir ""
  StrCpy $OrgUpgradeInstallMode ""
  StrCpy $OrgUpgradeRegistryRoot ""
  StrCpy $OrgUpgradeExe ""

  Push "HKCU"
  Call orgtreeProbeUpgradeInstall
  ${if} $OrgUpgradeProbeValid == "1"
    IntOp $OrgUpgradeCandidateCount $OrgUpgradeCandidateCount + 1
    StrCpy $OrgUpgradeInstallDir $OrgUpgradeProbeDir
    StrCpy $OrgUpgradeInstallMode $OrgUpgradeProbeMode
    StrCpy $OrgUpgradeRegistryRoot $OrgUpgradeProbeRoot
  ${endif}

  Push "HKLM"
  Call orgtreeProbeUpgradeInstall
  ${if} $OrgUpgradeProbeValid == "1"
    IntOp $OrgUpgradeCandidateCount $OrgUpgradeCandidateCount + 1
    StrCpy $OrgUpgradeInstallDir $OrgUpgradeProbeDir
    StrCpy $OrgUpgradeInstallMode $OrgUpgradeProbeMode
    StrCpy $OrgUpgradeRegistryRoot $OrgUpgradeProbeRoot
  ${endif}

  ${if} $OrgUpgradeCandidateCount == "1"
    StrCpy $OrgUpgradeAvailable "1"
    StrCpy $OrgUpgradeExe "$OrgUpgradeInstallDir\${APP_EXECUTABLE_FILENAME}"
  ${endif}
FunctionEnd

Function orgtreeCloseForUpgrade
orgtreeUpgradeShutdownAttempt:
  DetailPrint "Requesting a graceful Orgtree shutdown..."
  # The background engine runs with no window at all (the boot task starts it),
  # so the helper asks it to stop itself when it holds the installation, and
  # gives it the engine's own stop budget. On an all-users installation the
  # boot preflight's Prepare also stops it, so there the helper leaves the
  # engine's tree to Prepare instead of refusing (docket
  # installer-can-t-replace-a-running-orgtree-an-ins).
  StrCpy $OrgUpgradeBootFlag ""
  ${if} $OrgUpgradeInstallMode == "all"
    StrCpy $OrgUpgradeBootFlag " -BootManaged"
  ${endif}
  # $PLUGINSDIR is deleted when the installer exits, so the lifecycle record is
  # written outside it. RC1 failed here with three anonymous words and no way to
  # tell which step produced them, which took two release candidates to read
  # correctly; this file is what makes the next failure answerable without
  # asking the operator to reproduce it.
  nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\installer-upgrade.ps1" -InstallDir "$OrgUpgradeInstallDir" -ExecutablePath "$OrgUpgradeExe" -TimeoutSeconds 45 -EngineStopSeconds 150$OrgUpgradeBootFlag -LogPath "$TEMP\orgtree-installer-upgrade.log"'
  Pop $0
  Pop $1
  ${if} $0 == 0
    DetailPrint "Orgtree is closed; continuing the upgrade."
    !insertmacro OrgLog "app-closed" "the running Orgtree confirmed a graceful shutdown"
    Push "1"
    Return
  ${endif}
  DetailPrint "Graceful shutdown did not complete: $1"
  !insertmacro OrgLog "app-close-failed" "graceful shutdown did not complete: $1"
  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Orgtree is still running or could not be verified as closed.$\r$\n$1$\r$\nRetry to request a graceful close again, or Cancel to leave the existing installation untouched." /SD IDCANCEL IDRETRY orgtreeUpgradeShutdownAttempt IDCANCEL orgtreeUpgradeShutdownCancel
  Push "0"
  Return
orgtreeUpgradeShutdownCancel:
  !insertmacro OrgLog "app-close-cancelled" "the user chose to leave the existing installation untouched"
  Push "0"
FunctionEnd
!macroend

!macro customWelcomePage
  !ifndef BUILD_UNINSTALLER
    # Make every page's skip hook respond to the manual Upgrade choice. The
    # original `_isUpdated` test is evaluated from its snapshot during
    # customInit, so the established --updated entry point remains supported.
    !undef isUpdated
    !define isUpdated '$OrgUpgradeSelected == "1"'

    !insertmacro orgtreeUpgradeFunctions
    !insertmacro MUI_PAGE_INIT
    PageEx custom
      # A custom NSIS page has a creator and leave callback (the three-callback
      # form is for built-in pages). The creator performs the preflight before
      # creating controls, so an ineligible install never reaches the page.
      PageCallbacks orgtreeUpgradePageShow orgtreeUpgradePageLeave
      Caption " "
    PageExEnd

    Function orgtreeUpgradePageShow
      # The choice is already made — by the --updated entry point, or by the
      # outer instance that already passed this page and elevated for an
      # all-users install (either Upgrade or Advanced setup -> All users).
      # Skip the page WITHOUT re-detecting: detection rewrites
      # $OrgUpgradeInstallDir and the other recorded values from whatever this
      # process can read, and an elevated inner instance re-runs initMultiUser
      # without /allusers (so under split-token UAC it still sees the per-user
      # HKCU record until MultiUser.InstallModePre runs setInstallModePerAllUsers).
      ${if} $OrgUpgradeSelected == "1"
      ${orif} ${UAC_IsInnerInstance}
        Abort
      ${endif}
      Call orgtreeDetectUpgradeInstall
      ${if} $OrgUpgradeAvailable != "1"
        Abort
      ${endif}
      StrCpy $OrgUpgradeChoice ""
      !insertmacro MUI_HEADER_TEXT "Upgrade Orgtree" "An existing Orgtree installation was found."
      nsDialogs::Create 1018
      Pop $OrgtreeUpgradePage
      ${if} $OrgtreeUpgradePage == error
        Abort
      ${endif}
      ${NSD_CreateLabel} 0u 0u 300u 22u "Upgrade the existing installation using its recorded settings."
      Pop $OrgUpgradePageLabel
      ${NSD_CreateLabel} 0u 27u 300u 34u "Install location: $OrgUpgradeInstallDir"
      Pop $OrgUpgradePathLabel
      ${if} $OrgUpgradeInstallMode == "all"
        ${NSD_CreateLabel} 0u 65u 300u 20u "Scope: all users (kept unchanged)"
      ${else}
        ${NSD_CreateLabel} 0u 65u 300u 20u "Scope: current user (kept unchanged)"
      ${endif}
      Pop $OrgUpgradeScopeLabel
      ${NSD_CreateButton} 0u 98u 110u 16u "&Upgrade"
      Pop $OrgUpgradeButton
      ${NSD_OnClick} $OrgUpgradeButton orgtreeUpgradeChooseUpgrade
      ${NSD_CreateButton} 122u 98u 110u 16u "&Advanced setup"
      Pop $OrgUpgradeAdvancedButton
      ${NSD_OnClick} $OrgUpgradeAdvancedButton orgtreeUpgradeChooseAdvanced
      nsDialogs::Show
    FunctionEnd

    Function orgtreeUpgradeChooseUpgrade
      Pop $0
      StrCpy $OrgUpgradeChoice "upgrade"
      GetDlgItem $1 $HWNDPARENT 1
      SendMessage $1 ${BM_CLICK} 0 0
    FunctionEnd

    Function orgtreeUpgradeChooseAdvanced
      Pop $0
      StrCpy $OrgUpgradeChoice "advanced"
      GetDlgItem $1 $HWNDPARENT 1
      SendMessage $1 ${BM_CLICK} 0 0
    FunctionEnd

    Function orgtreeUpgradePageLeave
      ${if} $OrgUpgradeChoice == "upgrade"
        # Set the recorded scope and directory before asking the app to close;
        # the subsequent mode/directory pages are skipped from this state.
        StrCpy $INSTDIR $OrgUpgradeInstallDir
        ${if} $OrgUpgradeInstallMode == "all"
          SetShellVarContext all
        ${else}
          SetShellVarContext current
        ${endif}
        Call orgtreeCloseForUpgrade
        Pop $0
        ${if} $0 != "1"
          Quit
        ${endif}
        !ifndef HIDE_RUN_AFTER_FINISH
        Call orgtreePrepareUpgradeRelaunch
        ${if} $OrgUpgradeRelaunchPrepared != "1"
          SetErrorLevel 2
          Quit
        ${endif}
        !endif
        StrCpy $OrgUpgradeSelected "1"
      ${elseif} $OrgUpgradeChoice == "advanced"
        StrCpy $OrgUpgradeSelected "0"
        StrCpy $OrgUpgradeInstallDir ""
        StrCpy $OrgUpgradeInstallMode ""
        StrCpy $OrgUpgradeRegistryRoot ""
        StrCpy $OrgUpgradeExe ""
      ${else}
        # Pressing the standard Next button without choosing is the explicit
        # opt-out: continue through the normal full setup pages.
        StrCpy $OrgUpgradeChoice "advanced"
        StrCpy $OrgUpgradeSelected "0"
        StrCpy $OrgUpgradeInstallDir ""
        StrCpy $OrgUpgradeInstallMode ""
        StrCpy $OrgUpgradeRegistryRoot ""
        StrCpy $OrgUpgradeExe ""
      ${endif}
    FunctionEnd
    !define ORGTREE_UPGRADE_PAGE_DEFINED
  !endif
!macroend

!macro customInstallMode
  !ifndef BUILD_UNINSTALLER
    ${if} $OrgUpgradeSelected == "1"
      ${if} $OrgUpgradeInstallMode == "all"
        # ELEVATE HERE, AT INSTALL-MODE SELECTION.
        #
        # This is where electron-builder elevates for every other all-users
        # install (templates/nsis/multiUserUi.nsh, both the page PRE and the
        # page LEAVE), and its own comment in installer.nsi says so: "For a
        # non-silent install, the elevation will be triggered when the install
        # mode is selected in the UI". The Upgrade choice reaches this macro
        # and then Aborts the mode page, so before this fix it skipped the one
        # place the installer ever elevated, and the first thing to notice was
        # the boot preflight section — half way through "Installing".
        #
        # Elevating from a section is what produced the 2.1.3-RC4 field
        # failure: UAC_RunElevated starts a SECOND complete wizard, and the
        # first one sits blocked waiting for it. Because that call did not
        # hide its own window first, the user was left looking at an
        # "Installing" page frozen at 3% with a second Setup window behind it,
        # and nothing ever moved again.
        #
        # ShowWindow ... SW_HIDE is therefore not cosmetic. Every elevation
        # site in electron-builder does it, and it is what makes the outer
        # instance disappear instead of impersonating a hung installer.
        ${ifNot} ${UAC_IsAdmin}
          # ⚠ WRITTEN BEFORE THE PROMPT, NOT AFTER IT. This is the point
          # decision 8 is about: from here the next thing that happens is a
          # Windows permission prompt, and if it is declined the only process
          # that could describe the decline is this one. A log line written
          # after the call would already be a log line written after the answer.
          #
          # It also marks the one stage that can legitimately take a long time.
          # An installer that sits here for thirty seconds is a person reading a
          # prompt, not a wedge — and on the machine that failed, the app
          # restarted about thirty seconds after launching the installer twice.
          !insertmacro OrgLog "elevation-requested" "asking for administrator rights to upgrade [$OrgUpgradeInstallDir]; a prompt is now in front of the user"
          ShowWindow $HWNDPARENT ${SW_HIDE}
          !insertmacro UAC_RunElevated
          ${if} $0 == 0
          ${andif} $1 == 1
            # The elevated instance ran the entire upgrade. This process is
            # only the wrapper around it and has nothing left to do.
            !insertmacro OrgLog "elevation-approved" "an elevated instance ran the upgrade; this outer process is done"
            Quit
          ${endif}

          # Anything else means no elevated instance did the work. Show this
          # window again and say what happened, rather than vanishing or —
          # far worse — carrying on without the rights needed to replace
          # files in a per-machine installation.
          ShowWindow $HWNDPARENT ${SW_SHOW}
          BringToFront
          # ⚠ THE EXACT REFUSAL, DISTINGUISHED AND MADE DURABLE. These three
          # cases were already told apart here and said out loud in a message
          # box — which is useless twice over on the silent update path, where
          # /SD IDOK dismisses it and nobody is watching anyway. The refusal is
          # now recorded as well as announced, and 1223 (the user said No) is
          # kept distinct from "this account cannot elevate at all" and from a
          # failure to even ask, because the three call for different answers.
          ${if} $0 == 1223
            !insertmacro OrgLog "elevation-declined" "the Windows permission prompt was DISMISSED by the user (1223); nothing was changed"
            MessageBox MB_OK|MB_ICONINFORMATION "Administrator approval is required to upgrade the installation in $OrgUpgradeInstallDir.$\r$\nNothing has been changed." /SD IDOK
          ${elseif} $0 == 0
            !insertmacro OrgLog "elevation-unavailable" "no administrator account was available to elevate to; nothing was changed"
            MessageBox MB_OK|MB_ICONSTOP "Upgrading the installation in $OrgUpgradeInstallDir requires an administrator account.$\r$\nNothing has been changed." /SD IDOK
          ${else}
            !insertmacro OrgLog "elevation-error" "could not request administrator approval, Windows error $0; nothing was changed"
            MessageBox MB_OK|MB_ICONSTOP "Setup could not request administrator approval (error $0).$\r$\nNothing has been changed." /SD IDOK
          ${endif}
          !insertmacro OrgLog "exit" "exit code 2 from install-mode elevation; the existing installation is untouched"
          SetErrorLevel 2
          Quit
        ${endif}
        !insertmacro setInstallModePerAllUsers
        !insertmacro OrgLog "mode" "all users, with administrator rights held"
      ${else}
        !insertmacro setInstallModePerUser
        !insertmacro OrgLog "mode" "per user"
      ${endif}
      StrCpy $INSTDIR $OrgUpgradeInstallDir
      !insertmacro OrgLog "destination-final" "installing into [$INSTDIR]"
      Abort
    ${endif}
  !endif
!macroend

!macro customInit
  # Existing clients already pass --updated, even when they omit /S.
  # Make the update entry point silent so upgrading FROM those clients also
  # skips the wizard. Every manually launched Setup keeps its pages — including
  # the elevated child of a manual Upgrade, which is a manual run too.
  !ifndef BUILD_UNINSTALLER
    # An --updated run is an Upgrade by definition, so record the selection the
    # page would otherwise have made. Every skip hook downstream reads it.
    ${if} ${orgtreeOriginalIsUpdated}
      StrCpy $OrgUpgradeSelected "1"
    ${endif}
  !endif
  # GATE ON THE REAL --updated ENTRY POINT, NOT ON THE REDEFINED ${isUpdated}.
  #
  # This whole block belongs to the auto-updater's entry point: electron-updater
  # runs Setup with --updated (and --force-run), and that run is meant to be
  # silent and to relaunch the app by itself. The redefinition of `isUpdated`
  # further down exists for one narrow purpose — making electron-builder's page
  # skip hooks respond to a manual Upgrade choice — and it must not drag the
  # silent update entry point along with it.
  #
  # This line used to read `${if} ${isUpdated}`, which was safe only while the
  # comment below was true: a manual Upgrade selection happened on a page, long
  # after customInit. Carrying $OrgUpgradeSelected into the elevated inner
  # instance made it false. The inner instance now arrives at customInit with
  # the selection already set, matched the redefined predicate, and silenced
  # ITSELF. That was the 2.1.3-RC5 field failure: the outer instance hides
  # before elevating, the inner instance then had no window at all, so after
  # approving the prompt the user saw nothing — no Installing page, and no
  # finish page, which is the only place an assisted installer offers to run
  # the app. The install completed and the desktop was never relaunched.
  #
  # The snapshot expands here, after electron-builder's StdUtils plugin
  # directory is registered. Expanding `_isUpdated` while this include is
  # parsed would run before StdUtils.dll is available.
  ${if} ${orgtreeOriginalIsUpdated}
    SetSilent silent
    # The entry point, recorded before the destination is resolved below, so a
    # log that stops here still says which route the run took.
    !insertmacro OrgLog "entry" "silent update entry point (--updated); INSTDIR at init = $INSTDIR"
    # Preserve the old one-click/update entry point. Only --updated reaches
    # here, so these never overwrite the values an elevated inner instance
    # inherited in preInit from the outer instance's recorded selection.
    !ifndef BUILD_UNINSTALLER
      StrCpy $OrgUpgradeChoice "upgrade"
      StrCpy $OrgUpgradeInstallMode $installMode
      StrCpy $OrgUpgradeInstallDir $INSTDIR
    !endif
    !ifndef INSTALL_MODE_PER_ALL_USERS
      !insertmacro GetDParameter $R2
      # ⚠ THE DESTINATION AS PARSED, not as sent. This is the field the incident
      # investigation most needed and did not have: the application could only
      # record what it PASSED, and the question was what the installer received
      # and made of it. Logged before the mode switches below act on it.
      !insertmacro OrgLog "destination" "/D= parsed as [$R2]; per-machine registered [$perMachineInstallationFolder]; per-user registered [$perUserInstallationFolder]"
      ${if} $R2 != ""
        GetFullPathName $R2 $R2
        GetFullPathName $R3 $perMachineInstallationFolder
        GetFullPathName $R4 $perUserInstallationFolder
        ${if} $perMachineInstallationFolder != ""
        ${andif} $R2 == $R3
          !insertmacro setInstallModePerAllUsers
          !insertmacro OrgLog "scope" "all users, matched the registered per-machine location"
        ${elseif} $perUserInstallationFolder != ""
        ${andif} $R2 == $R4
          !insertmacro setInstallModePerUser
          !insertmacro OrgLog "scope" "per user, matched the registered per-user location"
        ${else}
          !insertmacro OrgLog "scope" "kept the default scope: the parsed destination matched neither registered location"
        ${endif}
      ${endif}
    !endif

    # THE TARGET, RE-RECORDED FROM THE RESOLVED DESTINATION. Everything above
    # this line can still move it: setInstallModePerAllUsers and
    # setInstallModePerUser both rewrite $INSTDIR from the registered location
    # (and then from /D= again), so the values copied a few lines up are the
    # ones this run STARTED with, not the ones it will install into.
    #
    # ⚠ $OrgUpgradeExe WAS NEVER SET ON THIS PATH AT ALL, and that stranded the
    # silent route twice over. The only other assignment lives in
    # orgtreeDetectUpgradeInstall, which is reached from the upgrade PAGE —
    # skipped under silence — so a silent --updated run carried an empty
    # executable into orgtreeCloseForUpgrade. That call passes it as
    # -ExecutablePath to installer-upgrade.ps1, where the parameter is a
    # mandatory non-empty string: PowerShell refuses the binding with "Cannot
    # bind argument to parameter 'ExecutablePath' because it is an empty
    # string", the helper's body never runs, no graceful shutdown is ever
    # requested, and the silent message box defaults to Cancel. An elevated
    # inner instance inherited the same empty value and did not repair it.
    # Elevating correctly would still have hit that wall.
    #
    # Recorded BEFORE the elevation below so a log that stops at a declined
    # prompt still names the destination the run had resolved.
    !ifndef BUILD_UNINSTALLER
      StrCpy $OrgUpgradeInstallMode $installMode
      StrCpy $OrgUpgradeInstallDir $INSTDIR
      StrCpy $OrgUpgradeExe "$INSTDIR\${APP_EXECUTABLE_FILENAME}"
      ${if} $installMode == "all"
        StrCpy $OrgUpgradeRegistryRoot "HKLM"
      ${else}
        StrCpy $OrgUpgradeRegistryRoot "HKCU"
      ${endif}
      !insertmacro OrgLog "target" "silent update target resolved: scope [$OrgUpgradeInstallMode], directory [$OrgUpgradeInstallDir], executable [$OrgUpgradeExe]"
    !endif

    # ELEVATE HERE FOR A SILENT ALL-USERS UPDATE, AND THE POSITION IS THE WHOLE
    # POINT. This is the defect that stranded 2.1.3 clients: they could not
    # update at all, and every retry took the identical route.
    #
    # A silent --updated run reaches NO PAGE, so it never reaches
    # customInstallMode — the install-mode page PRE callback is the only place
    # this installer elevated, and page callbacks do not run under silence.
    #
    # electron-builder DOES ship a silent counterpart, and it is worth being
    # precise about why it did not save us. templates/nsis/installer.nsi has an
    # elevation block whose own comment reads "If we're running a silent upgrade
    # of a per-machine installation, elevate so extracting the new app will
    # succeed" — but it sits at the TOP OF `Section "install"`. Our boot
    # preflight section is defined through customHeader, which installer.nsi
    # expands at line 45, while `Section "install"` is declared at line 94. NSIS
    # runs sections in declaration order, so OUR section runs FIRST, finds no
    # administrator rights, and quits with error 2 before the stock elevation
    # block is ever reached. The stock path is not missing; it is unreachable.
    #
    # Elevating here rather than relying on that block is deliberate. Its guard
    # is `$hasPerMachineInstallation == "1"`, which is read from the HKLM
    # InstallLocation value, while the decision that actually matters to us is
    # the resolved $installMode — and the /D= block directly above can make
    # those two disagree. Depending on a condition that is merely usually the
    # same as ours is how this class of bug returns.
    #
    # WHY .onInit AND NOT A SECTION. Elevating from a section is the 2.1.3-RC4
    # field failure recorded in the boot preflight below: UAC_RunElevated starts
    # a second complete wizard and blocks the first, which sat visible at 3%
    # forever. .onInit runs before every section and before every page, so there
    # is no half-drawn installer to strand.
    #
    # WHY THIS DOES NOT REPEAT THE RC5 FAILURE. The inner instance inherits
    # --updated on its command line, so it is silent too — which is correct
    # here, because a background update is meant to be invisible. RC5 was a
    # MANUAL upgrade whose inner instance was silenced by the redefined
    # ${isUpdated}; this block is gated on ${orgtreeOriginalIsUpdated}, the real
    # command-line entry point, so a manual Upgrade never enters it at all and
    # keeps every page it has today.
    !ifndef BUILD_UNINSTALLER
    !ifndef INSTALL_MODE_PER_ALL_USERS
      ${if} $installMode == "all"
        ${ifNot} ${UAC_IsAdmin}
          # An inner instance that lacked admin has already been refused by
          # electron-builder's own initMultiUser, so reaching this line as the
          # inner instance should be impossible. It is guarded rather than
          # assumed, because the failure it would produce is an elevation loop.
          ${ifNot} ${UAC_IsInnerInstance}
            # THE RETURN CONTRACT, QUOTED FROM THE PINNED PLUGIN. Every branch
            # below exists because of a specific line of
            # node_modules/app-builder-lib/templates/nsis/include/UAC.nsh:
            #   $0  Win32 error; 0 = the elevation OPERATION succeeded, 1223 =
            #       the user dismissed the prompt, anything else is fatal.
            #   $1  when $0 == 0: 0 = UAC unsupported by this OS, 1 = an
            #       elevated CHILD was started and this process is only its
            #       wrapper, 2 = this process is already high-integrity,
            #       3 = call RunElevated again (a NON-ADMIN account was typed
            #       into the credential prompt).
            #   $2  when $0 == 0 && $1 == 1: THE CHILD'S EXIT CODE. The NSIS
            #       error level is set from it as well.
            #   $3  when $0 == 0: 1 if the user is in the administrators group.
            #
            # ⚠ STARTING A CHILD IS NOT INSTALLING SUCCESSFULLY. $1 == 1 says a
            # child ran to completion, not that it worked — the child's own
            # result is in $2, and an earlier version of this block wrote
            # SetErrorLevel 0 for every $1 == 1, which turned a child that died
            # with 1603 into "update succeeded" for the only reader of that
            # code, the auto-updater. Elevation ACCEPTANCE and installation
            # OUTCOME are two different answers and both are reported.
            StrCpy $OrgUpgradeElevateAttempts "0"
orgtreeSilentElevateAttempt:
            IntOp $OrgUpgradeElevateAttempts $OrgUpgradeElevateAttempts + 1
            # Written BEFORE the prompt for the same reason as the manual path:
            # from here the next thing that happens is a permission prompt, and
            # if it is declined this is the only process that can say so.
            !insertmacro OrgLog "elevation-requested" "silent update of an all-users installation in [$INSTDIR]; asking for administrator rights (attempt $OrgUpgradeElevateAttempts)"
            ShowWindow $HWNDPARENT ${SW_HIDE}
            !insertmacro UAC_RunElevated
            ${if} $0 == 0
            ${andif} $1 == 1
              ${if} $2 == 0
                !insertmacro OrgLog "elevation-child-succeeded" "the elevated instance ran the silent update and exited 0; this outer process is done"
                # ⚠ SAY SUCCESS EXPLICITLY. Quitting from .onInit exits with
                # code 2 by default — measured, not assumed: every other cell of
                # the fixture matrix in tools/test-installer-silent-elevation.mjs
                # exits 0 and only this one returned 2. On the SILENT path that
                # exit code is the auto-updater's only signal, so leaving the
                # default would report a successful handoff as a failed update
                # and invite a retry of an upgrade that already happened.
                SetErrorLevel 0
              ${else}
                # The child is the process that actually installed, so its code
                # is the update's result and it is passed through UNCHANGED.
                # Reporting 0 here is what hides a failed all-users update from
                # the updater; reporting a flat 2 would hide WHICH failure it
                # was (1603 and friends are the diagnosable part).
                !insertmacro OrgLog "elevation-child-failed" "the elevated instance ran and FAILED with exit code $2; the update did not complete and this outer process reports that code unchanged"
                SetErrorLevel $2
              ${endif}
              Quit
            ${endif}
            ${if} $0 == 0
            ${andif} $1 == 3
              # Non-admin credentials were typed into the prompt. The plugin's
              # documented answer to this is to ask again, so this is a retry
              # rather than a failure — but a BOUNDED one: an unbounded loop
              # would re-prompt a machine with no usable administrator account
              # forever, and this path is entered by an unattended update.
              ${if} $OrgUpgradeElevateAttempts < 2
                !insertmacro OrgLog "elevation-retry" "the credentials supplied were not an administrator account; asking again (attempt $OrgUpgradeElevateAttempts of 2)"
                Goto orgtreeSilentElevateAttempt
              ${endif}
              !insertmacro OrgLog "elevation-refused" "no administrator credentials were supplied in 2 attempts; nothing was changed"
              SetErrorLevel 2
              Quit
            ${endif}
            ${if} $0 == 0
            ${andif} $1 == 2
              # Already high-integrity. ${UAC_IsAdmin} answered otherwise a few
              # lines above, so this should be unreachable — but the plugin
              # defines the value, and the safe reading of "you are already
              # elevated" is to CONTINUE this process rather than quit it.
              !insertmacro OrgLog "elevation-unnecessary" "UAC reports this process is already elevated; continuing without starting a child"
              Goto orgtreeSilentElevateDone
            ${endif}
            # No MessageBox on any of these paths. SetSilent is already in
            # force, so /SD would auto-dismiss it unseen; the exit code is what
            # the updater can act on, and the log is what a person can read
            # afterwards.
            ${if} $0 == 1223
              !insertmacro OrgLog "elevation-declined" "the Windows permission prompt was DISMISSED by the user (1223); nothing was changed"
            ${elseif} $0 == 0
              # $0 == 0 with $1 neither 1, 2 nor 3 means $1 == 0: the operating
              # system does not support UAC at all, so there is nothing to
              # elevate to.
              !insertmacro OrgLog "elevation-unavailable" "this system reports no UAC support, so an all-users update cannot be elevated; nothing was changed"
            ${else}
              !insertmacro OrgLog "elevation-error" "could not request administrator approval, Windows error $0; nothing was changed"
            ${endif}
            SetErrorLevel 2
            Quit
orgtreeSilentElevateDone:
          ${endif}
        ${else}
          !insertmacro OrgLog "elevation-held" "silent update already has administrator rights; no prompt needed"
        ${endif}
      ${endif}
    !endif
    !endif
  ${endif}
!macroend
!macro customFinishPage
  !ifndef BUILD_UNINSTALLER
    # electron-builder's stock page honors this flag, but customFinishPage
    # replaces that page. Apply it to BOTH manual Run and automatic upgrade
    # relaunch, including their helpers and preparation, for private builds.
    !ifndef HIDE_RUN_AFTER_FINISH
    # Fresh and Advanced setup retain electron-builder's normal Finish page.
    # An accepted Upgrade reaches this page only after install bookkeeping has
    # succeeded; schedule a post-exit launch and skip the extra click.
    #
    # ⚠ THE RUN ACTION HAS TO BE DEFINED HERE, BY US. Defining customFinishPage
    # at all takes the ELSE branch of app-builder-lib's assistedInstaller.nsh
    # away, and that branch is where the stock StartApp function and the
    # MUI_FINISHPAGE_RUN defines live. Without these two lines Modern UI shows
    # no launch control at all, so this page offered nothing but a Close button
    # — which is exactly what the failure path below now needs it to offer. A
    # message telling the user to start the application from Finish, on a page
    # with no way to do that, is a promise the installer cannot keep.
    !define MUI_FINISHPAGE_RUN
    !define MUI_FINISHPAGE_RUN_FUNCTION orgtreeFinishPageRun
    !define MUI_PAGE_CUSTOMFUNCTION_PRE orgtreeUpgradeFinishPagePre
    !endif
    !insertmacro MUI_PAGE_FINISH

    !ifndef HIDE_RUN_AFTER_FINISH
    # The Finish page's launch action, and the FALLBACK the upgrade path depends
    # on when it could not hand the relaunch to a helper.
    Function orgtreeFinishPageRun
      # Under the ORIGINAL user token, for the same reason the helper is: an
      # all-users upgrade runs this page in an elevated inner instance, and an
      # application started from there would run elevated for the rest of its
      # life. ExecShellAsUser answers with a token, never an exit code — see the
      # dispatch below for what the values mean.
      #
      # The target is the installed executable, which is GUI-subsystem, so this
      # allocates no console. It is deliberately NOT a script host: the
      # incident this work exists for was a console appearing at exactly this
      # moment in the flow.
      StrCpy $0 "$OrgUpgradeExe"
      ${if} $0 == ""
        StrCpy $0 "$INSTDIR\${APP_EXECUTABLE_FILENAME}"
      ${endif}
      # TAKE OWNERSHIP OR DO NOT LAUNCH. The helper may still be alive and about
      # to start the same application, so this is not "tell it to stop" — it is
      # an atomic claim that exactly one party can win.
      Call orgtreeClaimUpgradeLaunch
      ${if} $OrgUpgradeLaunchOwned == "other"
        # ⚠ A CLAIM IS NOT A LAUNCH THAT IS GOING TO HAPPEN, so what this says
        # depends on whether the owner was ever heard from.
        #
        # An acknowledged helper reported that it holds both the installer's
        # process handle and the launch, so "it will start" is a statement about
        # something that was observed. Without that acknowledgement the claim is
        # a RESERVATION BY AN UNKNOWN PARTY: it may be a helper that is still
        # coming, or one that took ownership and then died before it could tell
        # anyone — a claim whose marker write failed is exactly that shape. The
        # user is told the truth in that case and pointed at a control that
        # works, rather than being promised a start nobody may be left to
        # perform.
        #
        # What this never does is take the claim anyway. Stealing ownership from
        # a party that might be alive is how two copies start, and this
        # installer cannot tell a dead owner from a slow one.
        ${if} $OrgUpgradeRelaunchAcknowledged == "1"
          !insertmacro OrgLog "finish-run-owned-elsewhere" "the launch is owned by the relaunch helper, which acknowledged; leaving it to start [$0] after Setup closes"
          MessageBox MB_OK|MB_ICONINFORMATION "Orgtree will start as soon as Setup closes." /SD IDOK
        ${else}
          !insertmacro OrgLog "finish-run-owner-unknown" "a launch claim exists at [$OrgUpgradeRelaunchClaim] but its owner never acknowledged, so whether anything will start is unknown; directing the user to the shortcut"
          MessageBox MB_OK|MB_ICONEXCLAMATION "Setup cannot confirm whether Orgtree is about to start, so it has not started a second copy.$\r$\nIf Orgtree does not appear shortly, start it from its shortcut." /SD IDOK
        ${endif}
        Return
      ${endif}
      ${if} $OrgUpgradeLaunchOwned != "1"
        # ⚠ COULD NOT ESTABLISH OWNERSHIP, WHICH IS A FAILURE AND NOT A
        # PERMISSION. Launching here would be a guess about whether something
        # else is also launching, and reporting success would be a guess about
        # whether this worked. The user is told, and the shortcut still works.
        !insertmacro OrgLog "finish-run-unclaimable" "could not establish launch ownership at [$OrgUpgradeRelaunchClaim]; refusing to start a second copy"
        MessageBox MB_OK|MB_ICONEXCLAMATION "Orgtree could not be started from Setup, because it could not confirm that nothing else is starting it.$\r$\nStart Orgtree from its shortcut." /SD IDOK
        Return
      ${endif}
      # A per-user Setup already has the intended user's unelevated token.
      # Do not send that launch through Explorer/COM: on a busy first install
      # shell dispatch can fail even though opening the desktop shortcut later
      # works. Exec uses CreateProcess and returns after creation, without a
      # shell response/readiness deadline. The existing exclusive claim still
      # decides ownership BEFORE either path can launch.
      #
      # Install mode alone is NOT proof of the token. A per-user Setup can be
      # explicitly run as administrator, so only the UAC token observation
      # permits direct creation. Elevated Setup retains original-user dispatch;
      # an ambiguous shell failure never falls back to our elevated token.
      ${ifNot} ${UAC_IsAdmin}
        !insertmacro OrgLog "finish-run-native" "starting [$0] directly with Setup's unelevated token"
        ClearErrors
        Exec '"$0"'
        ${if} ${errors}
          StrCpy $1 "create-process-failed"
        ${else}
          StrCpy $1 "ok"
        ${endif}
      ${else}
        !insertmacro OrgLog "finish-run-as-user" "starting [$0] through the original user's shell from elevated Setup"
        ${StdUtils.ExecShellAsUser} $1 "$0" "open" ""
      ${endif}
      ${if} $1 == "ok"
      ${orif} $1 == "fallback"
        !insertmacro OrgLog "finish-run" "the user started [$0] from the Finish page"
      ${else}
        !insertmacro OrgLog "finish-run-failed" "starting [$0] from the Finish page failed with result $1"
        MessageBox MB_OK|MB_ICONEXCLAMATION "Orgtree could not be started (result: $1). You can start it from its shortcut." /SD IDOK
      ${endif}
    FunctionEnd

    # THE SHARED, ATOMIC LAUNCH CLAIM. Two parties can start the application
    # after an upgrade — the relaunch helper and the Finish page above — and
    # exactly one of them may. This is not a flag anybody reads and then acts
    # on: that has a window between the read and the launch, and an earlier
    # version of this file lost exactly that race. CreateFileW with CREATE_NEW
    # cannot succeed twice, so the kernel decides once and the loser knows.
    # orgtree-installer-relaunch.exe (engine/rs/orgtree-installer-relaunch)
    # claims the same path with CREATE_NEW too, from the other side.
    #
    # $OrgUpgradeLaunchOwned answers "1" (this process owns the launch), "other"
    # (somebody else got there first) or "" (ownership could not be established
    # at all). THE THIRD ONE IS A FAILURE, NOT A PERMISSION: it never licenses a
    # launch, and it is never reported as success.
    Function orgtreeClaimUpgradeLaunch
      StrCpy $OrgUpgradeLaunchOwned ""
      ${if} $OrgUpgradeRelaunchClaim == ""
        Call orgtreeResolveUpgradeLaunchClaim
      ${endif}
      ${if} $OrgUpgradeRelaunchClaim == ""
        !insertmacro OrgLog "launch-claim-unavailable" "no launch-ownership path could be resolved"
        Return
      ${endif}
      # GENERIC_WRITE, no sharing, CREATE_NEW, FILE_ATTRIBUTE_NORMAL. The `? e`
      # suffix pushes GetLastError, which is the only way to tell "somebody else
      # owns this" (ERROR_FILE_EXISTS, 80) from "this could not be done at all".
      StrCpy $9 "$OrgUpgradeRelaunchClaim"
      System::Call 'kernel32::CreateFileW(w r9, i 0x40000000, i 0, p 0, i 1, i 0x80, p 0) p .r8 ? e'
      Pop $7
      ${if} $8 == "-1"
        ${if} $7 == 80
          StrCpy $OrgUpgradeLaunchOwned "other"
          !insertmacro OrgLog "launch-claim-taken" "the launch is already owned by another party ([$OrgUpgradeRelaunchClaim] exists)"
        ${else}
          !insertmacro OrgLog "launch-claim-failed" "could not create the launch claim [$OrgUpgradeRelaunchClaim], Windows error $7"
        ${endif}
        Return
      ${endif}
      System::Call 'kernel32::CloseHandle(p r8)'
      StrCpy $OrgUpgradeLaunchOwned "1"
      !insertmacro OrgLog "launch-claim-held" "this installer process owns the launch ([$OrgUpgradeRelaunchClaim])"
    FunctionEnd

    # The claim is a FILE BESIDE the staged helper directory, never inside it:
    # the helper deletes that directory as it exits, and an ownership record
    # that disappears when one of the owners finishes is not an ownership
    # record.
    #
    # ⚠ AND ITS NAME IS UNIQUE PER INVOCATION, NOT PER PROCESS ID. An earlier
    # version derived it from the installer's pid alone. Windows REUSES process
    # ids, and this file outlives the run that made it, so a later install could
    # resolve the identical name, find a claim whose owner died weeks ago, and
    # conclude the launch belonged to somebody else — permanently refusing to
    # start the application it had just installed. A GUID is allocated ONCE per
    # invocation and then reused by everything that needs it: the dispatch that
    # hands it to the helper, the Finish page's own claim, and the elevated
    # inner instance, which inherits it in preInit rather than deriving its own.
    #
    # Nothing here ever deletes a claim it did not create. A stale file from an
    # unrelated invocation is somebody else's record, and it can no longer
    # collide with this one.
    Function orgtreeResolveUpgradeLaunchClaim
      ${if} $OrgUpgradeRelaunchClaim != ""
        Return
      ${endif}
      # $2 and $3 rather than $0/$1: the Finish page's run action holds the
      # executable path in $0 and its dispatch result in $1, and $1 in
      # particular must stay readable as the ExecShellAsUser token — testing
      # that token numerically is the 2.1.4-RC4 regression, and a guard in the
      # suite forbids `$1 != 0` appearing in this file at all.
      Push $2
      Push $3
      System::Call 'ole32::CoCreateGuid(g .r2) i .r3'
      ${if} $3 != 0
      ${orif} $2 == ""
        # No GUID: fall back to process id + tick count, which still survives
        # process-id reuse across installs, and say in the log that it happened.
        System::Call 'kernel32::GetCurrentProcessId() i .r2'
        System::Call 'kernel32::GetTickCount() i .r3'
        StrCpy $2 "$2-$3"
        !insertmacro OrgLog "launch-claim-identity" "no GUID available; using process id and tick count for the launch claim identity"
      ${endif}
      StrCpy $OrgUpgradeRelaunchClaim "$TEMP\OrgtreeInstallerRelaunch-$2.launch-claim"
      Pop $3
      Pop $2
    FunctionEnd

    # The dispatch is its own function so the compiled upgrade harness can
    # drive it against the REAL StdUtils.dll: the 2.1.4-RC4 field failure
    # ("error ok") lived exactly here, and a fixture that stubs the plugin
    # can never see it again.
    Function orgtreeDispatchUpgradeRelaunch
      # Start under the original user token, including for an elevated
      # all-users inner instance. The helper waits for this exact installer PID
      # before launching the newly installed desktop.
      #
      # ⚠ THE HOST MUST STAY GUI-SUBSYSTEM. ExecShellAsUser is a ShellExecute,
      # and ShellExecute cannot pass CREATE_NO_WINDOW, so Windows allocates a
      # console for any CONSOLE-SUBSYSTEM target. This line used to name
      # powershell.exe, which is console-subsystem, and on Windows 11 with
      # Windows Terminal as the default terminal that console appeared as a
      # visible WindowsTerminal.exe + OpenConsole.exe pair one second before the
      # upgraded app started, then sat there orphaned after PowerShell exited.
      #
      # -WindowStyle Hidden WAS ALREADY IN THOSE ARGUMENTS AND DID NOT PREVENT
      # IT: that is a PowerShell preference applied after PowerShell starts,
      # acting on its own console window, and under Windows Terminal there is no
      # classic window of its own to hide. Do not attempt to fix a recurrence by
      # adding hiding flags — hiding a console after it exists is the defect.
      #
      # ⚠ AND THE HOST MUST NOT BE SOMETHING POLICY CAN SWITCH OFF. The first
      # fix for the console used wscript.exe, which is GUI-subsystem and ships
      # with Windows — but Windows Script Host is disabled by policy on plenty
      # of managed machines, and a disabled WSH cannot run the script that would
      # have reported that it could not run. The dispatch would answer "ok", the
      # Finish page would be skipped, and nothing would start or be logged.
      #
      # orgtree-installer-relaunch.exe ships with this application (it replaced
      # the bundled pythonw.exe + installer-relaunch.py in 4.6.1), so on a
      # machine where a relaunch means anything it is present — and unlike a
      # policy switch, its absence is a FILE that can be checked, which is what
      # the guard below does before this process commits to skipping the Finish
      # page. It is GUI-subsystem, so no console is ever created, and it reaches
      # the real Win32 process APIs, so it waits on a handle instead of
      # interrogating WMI.
      #
      # ⚠ IT RUNS FROM $INSTDIR, NEVER FROM $TEMP. AppLocker's default
      # executable rules allow Program Files and refuse %TEMP%, which is why
      # pythonw.exe lived here too. The staging directory under $TEMP holds only
      # the ready marker, and the helper removes it as it exits.
      #
      # tests/installer-upgrade.test.mjs reads the PE subsystem byte of the
      # executable this line names and fails if it is console-subsystem, so a
      # regression here is caught without running an installer.
      StrCpy $OrgUpgradeRelaunchHost "$INSTDIR\resources\engine\orgtree-installer-relaunch.exe"
      ${ifNot} ${FileExists} "$OrgUpgradeRelaunchHost"
        # Checked BEFORE the dispatch, because the only thing worse than not
        # relaunching is skipping the Finish page and then not relaunching: the
        # user is left with no application and no button that would have started
        # one. Falling through leaves the normal Finish page in place.
        !insertmacro OrgLog "relaunch-host-missing" "no relaunch helper at [$OrgUpgradeRelaunchHost]; leaving the Finish page and its Run Orgtree action in place instead of scheduling a relaunch"
        Return
      ${endif}
      System::Call 'kernel32::GetCurrentProcessId() i .r0'
      StrCpy $OrgUpgradeRelaunchReadyMarker "$OrgUpgradeRelaunchDir\relaunch-started.txt"
      Delete "$OrgUpgradeRelaunchReadyMarker"
      # The helper is handed the SAME ownership path this installer's own Finish
      # action claims, because a claim only decides anything if both parties
      # name the same file.
      Call orgtreeResolveUpgradeLaunchClaim
      StrCpy $OrgUpgradeRelaunchArgs '$0 "$OrgUpgradeExe" "$OrgUpgradeRelaunchReadyMarker" "$OrgUpgradeRelaunchClaim"'
      ${StdUtils.ExecShellAsUser} $1 "$OrgUpgradeRelaunchHost" "open" "$OrgUpgradeRelaunchArgs"
      # StdUtils.ExecShellAsUser answers with a TOKEN, not an exit code —
      # testing it against 0 is the 2.1.4-RC4 field failure: the call
      # SUCCEEDED, returned "ok", and "ok" != 0 walked the success into the
      # error dialog as "(error ok)" while the Finish page stayed up.
      #   ok       — dispatched under the original (non-elevated) user
      #   fallback — the impersonation path was unavailable and the helper
      #              was dispatched with this process's own rights instead;
      #              the launch still happens exactly once after Setup exits
      # Anything else is a real failure and is shown verbatim.
      ${if} $1 == "ok"
      ${orif} $1 == "fallback"
        # ⚠ A SUCCESSFUL DISPATCH IS NOT A RUNNING HELPER. The token says the
        # shell accepted the request, nothing more, so this is where "it
        # started" stops being an assumption: the helper publishes its ready
        # marker once it holds both the installer's process handle and the
        # launch, and that is what makes this path safe against a host that
        # cannot execute, whatever the reason.
        #
        # An ABSENT acknowledgement, though, says less than it looks like it
        # does — see the else branch below. It does not mean the helper is not
        # holding the launch, because the claim is taken before the marker is
        # written and writing the marker can fail on its own.
        Call orgtreeAwaitUpgradeRelaunchHelper
        ${if} $OrgUpgradeRelaunchAcknowledged == "1"
          StrCpy $OrgUpgradeRelaunchScheduled "1"
          !insertmacro OrgLog "relaunch-scheduled" "the launch helper acknowledged; the replaced application will be started once this installer exits"
          StrCpy $OrgUpgradeRelaunchReady "1"
        ${else}
          # The helper never acknowledged, which means it never took ownership
          # either — the claim is made BEFORE the acknowledgement, so an
          # unacknowledged helper cannot be holding the launch. Nothing has to
          # be revoked here; the Finish page's Run action will claim when the
          # user presses it, and if a late helper claimed first the page says so
          # rather than starting a second copy.
          # ⚠ SAY ONLY WHAT IS KNOWN. An earlier version of this line claimed
          # the helper "never took launch ownership", which does not follow: the
          # claim is taken BEFORE the acknowledgement, so a helper whose marker
          # write failed owns the launch while looking exactly like one that
          # never started. Whether anything is holding the launch is unknown
          # from here, and the Finish page's own claim is what settles it.
          !insertmacro OrgLog "relaunch-unacknowledged" "the launch helper was dispatched (result $1) but never acknowledged; whether it holds the launch is unknown from here, and the Finish page keeps its Run Orgtree action"
          MessageBox MB_OK|MB_ICONEXCLAMATION "The upgrade completed, but Orgtree could not confirm that it will start after Setup closes.$\r$\nLeave Run Orgtree ticked on the next page to start it, or use its shortcut." /SD IDOK
        ${endif}
      ${else}
        !insertmacro OrgLog "relaunch-dispatch-failed" "the launch helper could not be dispatched (result $1), so nothing holds launch ownership; the Finish page keeps its Run Orgtree action"
        MessageBox MB_OK|MB_ICONEXCLAMATION "The upgrade completed, but Orgtree could not be scheduled to start after Setup closes (result: $1).$\r$\nLeave Run Orgtree ticked on the next page to start it, or use its shortcut." /SD IDOK
      ${endif}
    FunctionEnd

    # The acceptance handshake. Bounded by design: this runs on the Finish page
    # of an upgrade the user is waiting on, so it may cost a moment and must not
    # cost more than one. A helper that has not written its marker within this
    # window is treated as not running, which keeps the Finish page — the
    # conservative direction, because the alternative leaves the user with no
    # application and no button.
    Function orgtreeAwaitUpgradeRelaunchHelper
      StrCpy $OrgUpgradeRelaunchAcknowledged "0"
      StrCpy $R5 0
      ${do}
        ${if} ${FileExists} "$OrgUpgradeRelaunchReadyMarker"
          StrCpy $OrgUpgradeRelaunchAcknowledged "1"
          ${break}
        ${endif}
        Sleep 100
        IntOp $R5 $R5 + 1
      ${loopUntil} $R5 >= 50
    FunctionEnd

    Function orgtreeScheduleUpgradeRelaunch
      StrCpy $OrgUpgradeRelaunchReady "0"
      ${if} $OrgUpgradeRelaunchScheduled == "1"
        StrCpy $OrgUpgradeRelaunchReady "1"
        Return
      ${endif}
      # A silent/unattended invocation must not acquire this interactive
      # upgrade relaunch path.
      ${if} ${Silent}
        Return
      ${endif}
      ${if} $OrgUpgradeRelaunchPrepared != "1"
        Return
      ${endif}
      Call orgtreeDispatchUpgradeRelaunch
    FunctionEnd

    Function orgtreePrepareUpgradeRelaunch
      StrCpy $OrgUpgradeRelaunchPrepared "0"
      System::Call 'kernel32::GetCurrentProcessId() i .r0'
      StrCpy $OrgUpgradeRelaunchDir "$TEMP\OrgtreeInstallerRelaunch-$0"
      # Allocate this update's launch identity HERE, which is the earliest point
      # every later party can inherit it from: preparation runs before the
      # all-users elevation, so the elevated inner instance receives the same
      # identity in preInit instead of allocating a second one, and the dispatch
      # and the Finish page then reuse whatever is already set.
      Call orgtreeResolveUpgradeLaunchClaim
      # Filesystem instructions inherit NSIS's process-wide Error flag. The
      # upgrade probe and page flow legitimately perform optional reads before
      # reaching this function, so stale Errors must not turn a successful
      # extraction into a destructive-looking preparation failure.
      ClearErrors
      CreateDirectory $OrgUpgradeRelaunchDir
      ${if} ${Errors}
        MessageBox MB_OK|MB_ICONEXCLAMATION "The upgrade could not prepare its post-Setup launch helper. Nothing has been changed." /SD IDOK
        Return
      ${endif}
      StrCpy $OrgUpgradeRelaunchPrepared "1"
    FunctionEnd

    Function orgtreeUpgradeFinishPagePre
      ${if} $OrgUpgradeSelected == "1"
        Call orgtreeScheduleUpgradeRelaunch
        ${if} $OrgUpgradeRelaunchReady == "1"
          # Finish is the final page, so its normal page-pre skip closes the
          # successful upgrade without presenting Start Orgtree/Finish.
          Abort
        ${endif}
      ${endif}
    FunctionEnd
    !endif
  !endif
!macroend

# ---------------------------------------------------------------- installer log
# WHY THIS EXISTS. A 2.1.3 → 2.1.4 update failed in the field, twice on one
# machine. The application's own log proved what the APPLICATION did — attempt,
# layout, engine observed stopped, installer launched — and then said nothing,
# because from that point everything happens inside this installer and the
# installer left nothing behind. The one diagnostic it did write
# (orgtreeCloseForUpgrade's helper log) never ran on the silent path. So the
# investigation could not say which internal branch ended the run, and the
# leading hypothesis was later refuted by measurement, leaving the incident
# unexplained. This is the instrument that would have answered it.
#
# ⚠ APPENDED AS EACH STAGE COMPLETES, NEVER ASSEMBLED AND FLUSHED AT EXIT. The
# failure being diagnosed is an installer that stops partway; a log written at
# the end records nothing in exactly the case it exists for, and "last completed
# stage" only means anything if each stage was committed when it finished. Every
# call here opens, writes one line, and closes.
#
# ⚠ NOT IN $PLUGINSDIR. That directory is NSIS's private temporary plugin
# folder and is removed when the installer exits, which is half of why nothing
# survived last time. $EXEDIR is preferred: it is where Setup itself sits, so for
# an updater run it is the pending-download folder the application already knows
# the path of, and it belongs to the invoking user no matter which account
# approved elevation. $TEMP is the fallback when Setup was launched from
# somewhere unwritable.
#
# WHAT IS RECORDED: the received command line, the destination as parsed, the
# install scope, whether this process is elevated or an elevated inner instance,
# the elevation OUTCOME including the exact refusal, meaningful stages, the exit
# code where one is set, and the relaunch. No credentials and no user content —
# paths and switches only, which is what the application log already carries.
!define ORGTREE_LOG_MAX_BYTES 262144
!macro OrgLog stage detail
  StrCpy $OrgLogStage "${stage}"
  StrCpy $OrgLogDetail "${detail}"
  Call orgtreeInstallerLog
!macroend

# ----------------------------------------------------- per-user -> all-users
# When switching an existing per-user installation to all-users, the elevated
# inner instance inherits the original user's HKCU installation record captured
# in outer preInit. Before Prepare or Section "install" touches any files,
# Setup verifies the old uninstaller exists, gracefully closes the per-user
# tree (never reaching the uninstaller's stock Stop-Process -Force), removes
# the per-user copy under the original user's token if alternate-admin UAC was
# used (stopping cleanly before file copy on any failure), cleans leftover
# per-user shortcuts, and rewrites or removes any HKCU Run entry pointing at
# the old per-user Orgtree.exe.
!macro orgtreePrevPerUserFunctions
  Function orgtreeExtractExePath
    Exch $R0
    Push $R1
    Push $R2
    Push $R3
    orgtreeExtractTrim:
      StrCpy $R1 $R0 1
      StrCmp $R1 " " 0 orgtreeExtractTrimDone
      StrCpy $R0 $R0 "" 1
      Goto orgtreeExtractTrim
    orgtreeExtractTrimDone:
    StrCpy $R1 $R0 1
    StrCmp $R1 '"' 0 orgtreeExtractUnquoted
    StrCpy $R0 $R0 "" 1
    StrCpy $R2 0
    orgtreeExtractQuoteLoop:
      StrCpy $R3 $R0 1 $R2
      StrCmp $R3 "" orgtreeExtractQuoteFail
      StrCmp $R3 '"' orgtreeExtractQuoteFound
      IntOp $R2 $R2 + 1
      Goto orgtreeExtractQuoteLoop
    orgtreeExtractQuoteFail:
      StrCpy $R0 ""
      Goto orgtreeExtractDone
    orgtreeExtractQuoteFound:
      StrCpy $R0 $R0 $R2
      Goto orgtreeExtractDone
    orgtreeExtractUnquoted:
    StrCpy $R2 0
    orgtreeExtractSwitchLoop:
      StrCpy $R3 $R0 2 $R2
      StrCmp $R3 "" orgtreeExtractDone
      StrCmp $R3 " /" orgtreeExtractSwitchFound
      IntOp $R2 $R2 + 1
      Goto orgtreeExtractSwitchLoop
    orgtreeExtractSwitchFound:
      StrCpy $R0 $R0 $R2
    orgtreeExtractDone:
    Pop $R3
    Pop $R2
    Pop $R1
    Exch $R0
  FunctionEnd

  Function orgtreeParentDir
    Exch $R0
    Push $R1
    Push $R2
    Push $R3
    StrCpy $R1 0
    StrLen $R2 $R0
    orgtreeParentLoop:
      IntOp $R1 $R1 + 1
      IntCmp $R1 $R2 orgtreeParentNotFound 0 orgtreeParentNotFound
      StrCpy $R3 $R0 1 -$R1
      StrCmp $R3 "\" orgtreeParentFound
      Goto orgtreeParentLoop
    orgtreeParentNotFound:
      StrCpy $R0 ""
      Goto orgtreeParentDone
    orgtreeParentFound:
      StrCpy $R0 $R0 -$R1
    orgtreeParentDone:
    Pop $R3
    Pop $R2
    Pop $R1
    Exch $R0
  FunctionEnd

  Function orgtreeCapturePrevPerUser
    Push $0
    Push $1
    Push $2
    !ifdef APP_ARM64
      ${if} ${RunningX64}
        SetRegView 64
      ${endif}
      ${if} ${IsNativeARM64}
        SetRegView 64
      ${endif}
    !else
      !ifdef APP_64
        ${if} ${RunningX64}
          SetRegView 64
        ${endif}
      !endif
    !endif
    StrCpy $OrgPrevPerUserDir ""
    StrCpy $OrgPrevPerUserExe ""
    StrCpy $OrgPrevPerUserUninstall ""
    ReadRegStr $0 HKCU "${INSTALL_REGISTRY_KEY}" InstallLocation
    ReadRegStr $1 HKCU "${UNINSTALL_REGISTRY_KEY}" UninstallString
    !ifdef UNINSTALL_REGISTRY_KEY_2
      ${if} $1 == ""
        ReadRegStr $1 HKCU "${UNINSTALL_REGISTRY_KEY_2}" UninstallString
      ${endif}
    !endif
    StrCpy $2 ""
    ${if} $1 != ""
      Push $1
      Call orgtreeExtractExePath
      Pop $2
    ${endif}
    ${if} $0 == ""
    ${andif} $2 != ""
      Push $2
      Call orgtreeParentDir
      Pop $0
    ${endif}
    ${if} $0 != ""
      ClearErrors
      GetFullPathName $OrgPrevPerUserDir $0
      ${if} $OrgPrevPerUserDir == ""
        StrCpy $OrgPrevPerUserDir $0
      ${endif}
      StrCpy $OrgPrevPerUserExe "$OrgPrevPerUserDir\${APP_EXECUTABLE_FILENAME}"
      ${if} $2 != ""
        ClearErrors
        GetFullPathName $OrgPrevPerUserUninstall $2
        ${if} $OrgPrevPerUserUninstall == ""
          StrCpy $OrgPrevPerUserUninstall $2
        ${endif}
      ${endif}
    ${endif}
    Pop $2
    Pop $1
    Pop $0
  FunctionEnd

  Function orgtreeReadInnerPerUserDir
    Push $0
    Push $1
    Push $2
    ReadRegStr $0 HKCU "${INSTALL_REGISTRY_KEY}" InstallLocation
    ${if} $0 == ""
      ReadRegStr $1 HKCU "${UNINSTALL_REGISTRY_KEY}" UninstallString
      !ifdef UNINSTALL_REGISTRY_KEY_2
        ${if} $1 == ""
          ReadRegStr $1 HKCU "${UNINSTALL_REGISTRY_KEY_2}" UninstallString
        ${endif}
      !endif
      ${if} $1 != ""
        Push $1
        Call orgtreeExtractExePath
        Pop $2
        ${if} $2 != ""
          Push $2
          Call orgtreeParentDir
          Pop $0
        ${endif}
      ${endif}
    ${endif}
    ${if} $0 != ""
      Push $0
      ClearErrors
      GetFullPathName $0 $0
      ${if} $0 == ""
        Pop $0
      ${else}
        Pop $1
      ${endif}
    ${endif}
    Pop $2
    Pop $1
    Exch $0
  FunctionEnd

  Function orgtreeCheckPrevPerUserUninstallerAsUser
    StrCpy $0 "0"
    ${if} $OrgPrevPerUserUninstall != ""
    ${andif} ${FileExists} "$OrgPrevPerUserUninstall"
      StrCpy $0 "1"
    ${endif}
  FunctionEnd

  Function orgtreeClosePrevPerUserExec
    nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\installer-upgrade.ps1" -InstallDir "$OrgPrevPerUserDir" -ExecutablePath "$OrgPrevPerUserExe" -TimeoutSeconds 45 -EngineStopSeconds 150 -LogPath "$TEMP\orgtree-installer-upgrade.log"'
    Pop $0
    Pop $1
    StrCpy $1 $1 640
  FunctionEnd

  Function orgtreeClosePrevPerUser
  orgtreePrevPerUserCloseAttempt:
    DetailPrint "Requesting a graceful shutdown of the existing per-user Orgtree..."
    ${if} $OrgPrevPerUserAltAdmin == "1"
      StrCpy $0 "not-run"
      StrCpy $1 "original-user graceful shutdown helper did not run"
      !insertmacro UAC_AsUser_Call Function orgtreeClosePrevPerUserExec ${UAC_SYNCREGISTERS}
    ${else}
      Call orgtreeClosePrevPerUserExec
    ${endif}
    ${if} $0 == "0"
      DetailPrint "Previous per-user Orgtree is closed; continuing installation."
      !insertmacro OrgLog "prev-peruser-closed" "the running per-user Orgtree confirmed a graceful shutdown"
      Push "1"
      Return
    ${endif}
    DetailPrint "Graceful shutdown of per-user Orgtree did not complete: $1"
    !insertmacro OrgLog "prev-peruser-close-failed" "exit=$0; $1"
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Orgtree is still running or could not be verified as closed.$\r$\n$1$\r$\nRetry to request a graceful close again, or Cancel to leave the existing installation untouched." /SD IDCANCEL IDRETRY orgtreePrevPerUserCloseAttempt IDCANCEL orgtreePrevPerUserCloseCancel
    Push "0"
    Return
  orgtreePrevPerUserCloseCancel:
    !insertmacro OrgLog "prev-peruser-close-cancelled" "the user chose to leave the existing installation untouched"
    Push "0"
  FunctionEnd

  Function orgtreeRemovePerUserShortcutsHere
    SetShellVarContext current
    !ifdef SHORTCUT_NAME
      Delete "$DESKTOP\${SHORTCUT_NAME}.lnk"
      Delete "$SMPROGRAMS\${SHORTCUT_NAME}.lnk"
      !ifdef MENU_FILENAME
        Delete "$SMPROGRAMS\${MENU_FILENAME}\${SHORTCUT_NAME}.lnk"
        RMDir "$SMPROGRAMS\${MENU_FILENAME}"
      !endif
    !else
      Delete "$DESKTOP\Orgtree.lnk"
      Delete "$SMPROGRAMS\Orgtree.lnk"
      Delete "$SMPROGRAMS\Orgtree\Orgtree.lnk"
      RMDir "$SMPROGRAMS\Orgtree"
    !endif
    Delete "$SMPROGRAMS\Orgtree v2.lnk"
    Delete "$SMPROGRAMS\Orgtree\Orgtree v2.lnk"
  FunctionEnd

  Function orgtreeUninstallPrevPerUserAsUser
    ${if} $OrgPrevPerUserUninstall == ""
    ${orifNot} ${FileExists} "$OrgPrevPerUserUninstall"
      StrCpy $0 "1"
      StrCpy $1 "uninstaller-missing"
      Return
    ${endif}
    InitPluginsDir
    ClearErrors
    CopyFiles /SILENT "$OrgPrevPerUserUninstall" "$PLUGINSDIR\old-peruser-uninstaller.exe"
    ${if} ${Errors}
      ClearErrors
      ExecWait '"$OrgPrevPerUserUninstall" /S /KEEP_APP_DATA /currentuser --updated _?=$OrgPrevPerUserDir' $0
    ${else}
      ClearErrors
      ExecWait '"$PLUGINSDIR\old-peruser-uninstaller.exe" /S /KEEP_APP_DATA /currentuser --updated _?=$OrgPrevPerUserDir' $0
      ${if} ${Errors}
        ClearErrors
        ExecWait '"$OrgPrevPerUserUninstall" /S /KEEP_APP_DATA /currentuser --updated _?=$OrgPrevPerUserDir' $0
      ${endif}
    ${endif}
    ${if} ${Errors}
      StrCpy $0 "1"
      StrCpy $1 "uninstaller-launch-failed"
      Return
    ${endif}
    ${if} $0 != 0
      StrCpy $1 "uninstaller-exit-$0"
      Return
    ${endif}
    !ifdef APP_ARM64
      ${if} ${RunningX64}
        SetRegView 64
      ${endif}
      ${if} ${IsNativeARM64}
        SetRegView 64
      ${endif}
    !else
      !ifdef APP_64
        ${if} ${RunningX64}
          SetRegView 64
        ${endif}
      !endif
    !endif
    ${if} ${FileExists} "$OrgPrevPerUserExe"
      StrCpy $0 "1"
      StrCpy $1 "exe-still-present"
      Return
    ${endif}
    ReadRegStr $2 HKCU "${INSTALL_REGISTRY_KEY}" InstallLocation
    ${if} $2 == ""
      ReadRegStr $2 HKCU "${UNINSTALL_REGISTRY_KEY}" UninstallString
    ${endif}
    ${if} $2 != ""
      StrCpy $0 "1"
      StrCpy $1 "registry-still-present"
      Return
    ${endif}
    Call orgtreeRemovePerUserShortcutsHere
    StrCpy $0 "0"
    StrCpy $1 "ok"
  FunctionEnd

  Function orgtreeUpdatePrevPerUserRunExec
    nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\update-peruser-run-entry.ps1" -OldExecutablePath "$OrgPrevPerUserExe" -NewExecutablePath "$R0"'
    Pop $0
    Pop $1
    StrCpy $1 $1 640
  FunctionEnd
!macroend

!ifndef BUILD_UNINSTALLER
!ifndef ORGTREE_DEV_CHANNEL
!macro customUnInstallCheckCurrentUser
  StrCpy $2 ""
  ${if} ${Errors}
    StrCpy $2 "uninstaller-launch-failed"
  ${endif}
  ${if} $2 == ""
  ${andif} $R0 != 0
    StrCpy $2 "uninstaller-exit-$R0"
  ${endif}
  ${if} $2 == ""
  ${andif} $OrgPrevPerUserDir != ""
  ${andif} $OrgPrevPerUserAltAdmin != "1"
    ${if} ${FileExists} "$OrgPrevPerUserExe"
      StrCpy $2 "exe-still-present"
    ${else}
      ReadRegStr $3 HKCU "${INSTALL_REGISTRY_KEY}" InstallLocation
      ${if} $3 == ""
        ReadRegStr $3 HKCU "${UNINSTALL_REGISTRY_KEY}" UninstallString
      ${endif}
      ${if} $3 != ""
        StrCpy $2 "registry-still-present"
      ${endif}
    ${endif}
  ${endif}
  ${if} $2 != ""
    !insertmacro OrgLog "prev-peruser-uninstall-failed" "current-user check failed ($2) for [$OrgPrevPerUserDir]"
    Call orgtreeRestoreBootTasks
    MessageBox MB_OK|MB_ICONSTOP "Setup could not remove the existing per-user Orgtree installation in $OrgPrevPerUserDir ($2).$\r$\nUninstall the per-user copy first, then run Setup again.$\r$\nNo all-users files were installed." /SD IDOK
    SetErrorLevel 2
    Quit
  ${endif}
!macroend
!endif
!endif

!macro customHeader
  !ifndef BUILD_UNINSTALLER
    # OrgLogPath/OrgLogStage/OrgLogDetail are declared at the top of this file,
    # not here: this macro expands after the first OrgLog expansion.
    # Defined at top level so preInit can call it: preInit runs inside .onInit
    # and cannot declare functions, and it is also the earliest point in the
    # whole run — which is where the first line has to be written, because
    # anything later is after something that can already quit or be declined.
    Function orgtreeInstallerLog
      Push $0
      Push $1
      Push $2
      Push $3
      Push $4
      Push $5
      Push $6
      Push $7
      ${if} $OrgLogPath == "-"
        # A previous call found nowhere writable. Never ask the filesystem again.
        Goto orgLogDone
      ${endif}
      ${if} $OrgLogPath == ""
        StrCpy $OrgLogPath "$EXEDIR\orgtree-installer.log"
        ClearErrors
        FileOpen $0 "$OrgLogPath" a
        ${if} ${errors}
          StrCpy $OrgLogPath "$TEMP\orgtree-installer.log"
          ClearErrors
          FileOpen $0 "$OrgLogPath" a
          ${if} ${errors}
            StrCpy $OrgLogPath "-"
            Goto orgLogDone
          ${endif}
        ${endif}
        # BOUNDED, and rotated on the FIRST write of a run rather than mid-run,
        # so a single installer's own lines are never split across a rotation.
        FileSeek $0 0 END $1
        ${if} $1 > ${ORGTREE_LOG_MAX_BYTES}
          FileClose $0
          Delete "$OrgLogPath"
          ClearErrors
          FileOpen $0 "$OrgLogPath" a
          ${if} ${errors}
            StrCpy $OrgLogPath "-"
            Goto orgLogDone
          ${endif}
        ${endif}
      ${else}
        ClearErrors
        FileOpen $0 "$OrgLogPath" a
        ${if} ${errors}
          # Transient: do not latch. A later stage may still be recordable, and
          # losing one line is better than losing the rest of the run.
          Goto orgLogDone
        ${endif}
        FileSeek $0 0 END
      ${endif}
      ${GetTime} "" "L" $2 $3 $4 $5 $6 $7 $R9
      FileWrite $0 "$4-$3-$2 $6:$7:$R9 [$OrgLogStage] $OrgLogDetail$\r$\n"
      FileClose $0
      orgLogDone:
      Pop $7
      Pop $6
      Pop $5
      Pop $4
      Pop $3
      Pop $2
      Pop $1
      Pop $0
    FunctionEnd
    # Sections execute in declaration order, before bundled uninstall/copy.
    # Unlike a page hook, this also runs during silent installations.
    !ifdef ORGTREE_DEV_CHANNEL
      # The dev channel COMPILES the boot machinery out rather than gating it
      # at run time: the guard makes the all-users mode unreachable, and NSIS
      # treats the then-unreferenced Var/StrFunc pieces as fatal warnings.
      # Declared before everything else so it executes first: a dev install
      # that somehow selected the all-users scope ends here, before anything
      # elevates or touches the scheduled task.
      Section "-Orgtree dev channel scope guard"
        !insertmacro orgtreeDevScopeGuard
      SectionEnd
    !else
    Var BootOperatorSid
    !insertmacro orgtreePrevPerUserFunctions
    Function orgtreeRestoreBootTasks
      ${if} $OrgBootPending == "1"
        Push $0
        Push $1
        nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\register-boot-engine.ps1" -Action Rollback -InstallMode all -InstallDir "$INSTDIR"'
        Pop $0
        Pop $1
        StrCpy $1 $1 640
        !insertmacro OrgLog "boot-rollback" "exit=$0; $1"
        ${if} $0 == "0"
          StrCpy $OrgBootPending "0"
        ${endif}
        Pop $1
        Pop $0
      ${endif}
    FunctionEnd
    Function .onInstFailed
      Call orgtreeRestoreBootTasks
    FunctionEnd
    Function .onGUIEnd
      # GUI fallback only: silent explicit exits use OrgQuit. Successful
      # commits clear pending, so normal completion performs no rollback.
      Call orgtreeRestoreBootTasks
    FunctionEnd
    Section "-Orgtree boot preflight"
      ${if} $installMode == "all"
        ${if} $OrgUpgradeSelected == "1"
          # Re-check immediately before touching boot state: a boot-managed
          # instance that reappeared after the page must be closed through the
          # same graceful, no-force-kill path.
          Call orgtreeCloseForUpgrade
          Pop $0
          ${if} $0 != "1"
            !insertmacro OrgLog "exit" "stopped before the boot preflight because Orgtree could not be confirmed closed; nothing was changed"
            Quit
          ${endif}
        ${endif}
        # NO ELEVATION HERE — this is the 2.1.3-RC4 field failure.
        #
        # This section used to call UAC_RunElevated at exactly this point.
        # That starts a second complete installer wizard and blocks this one
        # until it finishes, and because this window was never hidden the user
        # was left staring at an "Installing" page stopped at 3% with the text
        # "Orgtree is closed; continuing the upgrade." and a second Setup
        # window behind it. Nothing was ever written, and it never recovered.
        # The user confirmed the second window; the boot task being left
        # enabled confirms this section never got past this line.
        #
        # Elevation belongs at install-mode selection, where electron-builder
        # puts it and where customInstallMode now performs it. Arriving here
        # without administrator rights is therefore a defect in that ordering,
        # not a situation a user can be in — so it is named and stops, rather
        # than silently opening another installer.
        ${ifNot} ${UAC_IsAdmin}
          DetailPrint "Boot preflight reached without administrator rights."
          !insertmacro OrgLog "exit" "exit code 2: the boot preflight was reached without administrator rights, which is an ordering defect rather than a user situation"
          MessageBox MB_OK|MB_ICONSTOP "Setup does not have the administrator rights it needs to update the Orgtree boot startup entry.$\r$\nThe existing installation has not been changed." /SD IDOK
          SetErrorLevel 2
          Quit
        ${endif}
        StrCpy $OrgPrevPerUserAltAdmin "0"
        ${if} ${UAC_IsInnerInstance}
          nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "[Console]::Write([Security.Principal.WindowsIdentity]::GetCurrent().User.Value)"'
          Pop $0
          Pop $OrgInnerSid
          ${StrTrimNewLines} $OrgInnerSid $OrgInnerSid
          ${if} $0 != 0
            StrCpy $OrgInnerSid ""
          ${endif}
          ${if} $OrgInnerSid == ""
          ${orif} $BootOperatorSid == ""
          ${orif} $OrgInnerSid != $BootOperatorSid
            StrCpy $OrgPrevPerUserAltAdmin "1"
            !insertmacro OrgLog "prev-peruser-alt-admin" "elevated account [$OrgInnerSid] differs from operator [$BootOperatorSid]"
          ${elseif} $OrgPrevPerUserDir != ""
            Call orgtreeReadInnerPerUserDir
            Pop $2
            ${if} $2 != $OrgPrevPerUserDir
              StrCpy $OrgPrevPerUserAltAdmin "1"
              !insertmacro OrgLog "prev-peruser-alt-admin" "inner HKCU [$2] != outer [$OrgPrevPerUserDir]"
            ${endif}
          ${endif}
        ${endif}
        ${if} $OrgPrevPerUserDir != ""
          # Verify the old per-user uninstaller exists BEFORE closing the app,
          # touching boot tasks, or copying any files.
          StrCpy $0 "0"
          ${if} $OrgPrevPerUserAltAdmin == "1"
            !insertmacro UAC_AsUser_Call Function orgtreeCheckPrevPerUserUninstallerAsUser ${UAC_SYNCREGISTERS}
          ${else}
            Call orgtreeCheckPrevPerUserUninstallerAsUser
          ${endif}
          ${if} $0 != "1"
            !insertmacro OrgLog "prev-peruser-uninstaller-missing" "uninstaller [$OrgPrevPerUserUninstall] for [$OrgPrevPerUserDir] was not found; stopping before any change"
            MessageBox MB_OK|MB_ICONSTOP "Setup found an existing per-user Orgtree installation in $OrgPrevPerUserDir, but its uninstaller could not be found.$\r$\nUninstall the per-user copy first, then run Setup again to install for all users.$\r$\nNothing has been changed." /SD IDOK
            SetErrorLevel 2
            Quit
          ${endif}
          # Gracefully close the prior per-user tree before Prepare and before
          # any uninstaller runs so no path reaches stock Stop-Process -Force.
          Call orgtreeClosePrevPerUser
          Pop $0
          ${if} $0 != "1"
            !insertmacro OrgLog "exit" "stopped before boot preflight because the per-user Orgtree could not be confirmed closed; nothing was changed"
            SetErrorLevel 2
            Quit
          ${endif}
        ${endif}
        !insertmacro BootHelpers
        # Prepare restores its own partial suspension on failure. Only a
        # successful Prepare arms our exit hooks; a refused preflight must not
        # replay a retained snapshot from an older installer transaction.
        StrCpy $OrgBootPending "0"
        StrCpy $OrgBootAction "Prepare"
        nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\register-boot-engine.ps1" -Action Prepare -InstallMode all -InstallDir "$INSTDIR" -OperatorSid "$BootOperatorSid"'
        !insertmacro BootResult
        StrCpy $OrgBootPending "1"
        ${if} $OrgPrevPerUserDir != ""
        ${andif} $OrgPrevPerUserAltAdmin == "1"
          # Alternate-admin UAC: stock installSection.nsh checks the admin's
          # HKCU instead of the original user's. Remove the original user's
          # per-user copy under their token BEFORE Section "install" copies any
          # all-users files; on any failure, roll back boot tasks and stop.
          StrCpy $0 "not-run"
          StrCpy $1 "original-user uninstaller helper did not run"
          !insertmacro UAC_AsUser_Call Function orgtreeUninstallPrevPerUserAsUser ${UAC_SYNCREGISTERS}
          ${if} $0 != "0"
            !insertmacro OrgLog "prev-peruser-uninstall-failed" "alt-admin exit=$0; detail=$1; dir=[$OrgPrevPerUserDir]"
            Call orgtreeRestoreBootTasks
            MessageBox MB_OK|MB_ICONSTOP "Setup could not remove the existing per-user Orgtree installation in $OrgPrevPerUserDir ($1).$\r$\nUninstall the per-user copy first or run Setup from an administrator account, then try again.$\r$\nNo all-users files were installed." /SD IDOK
            SetErrorLevel 2
            Quit
          ${endif}
          !insertmacro OrgLog "prev-peruser-uninstalled" "removed original user's per-user install [$OrgPrevPerUserDir] via outer user token"
        ${endif}
      ${endif}
    SectionEnd
    !endif
  !endif
!macroend
# For an explicit Upgrade, repeat the exact-path graceful close immediately
# before electron-builder copies files. Fresh/advanced installs retain the
# existing current-user running-app behavior.
!macro customCheckAppRunning
  !ifndef BUILD_UNINSTALLER
  !ifndef ORGTREE_DEV_CHANNEL
    # `installSection.nsh` expands `CHECK_APP_RUNNING` at compile time directly
    # before `!insertmacro uninstallOldVersion SHELL_CONTEXT` /
    # `HKEY_CURRENT_USER`, after `installUtil.nsh` has defined the stock macro.
    # Replace the macro here so alternate-admin UAC never uninstalls the
    # approving administrator's separate per-user copy. Note: NSIS 3.04 stores
    # all macros in one GrowBuf (`m_macros`); this is safe because electron-
    # builder includes `build/installer.nsh` (`customCheckAppRunning`) and
    # `allowOnlyOneInstallerInstance.nsh` (`CHECK_APP_RUNNING`) BEFORE
    # `installer.nsi:91` (`installUtil.nsh`, `uninstallOldVersion`), so
    # `!macroundef uninstallOldVersion` only shrinks bytes AFTER both active
    # macros.
    !ifmacrodef uninstallOldVersion
      !macroundef uninstallOldVersion
      !define ORGTREE_DEFINE_UNINSTALL_GUARD
      !include "${PROJECT_DIR}\build\installer.nsh"
    !endif
  !endif
  ${if} $OrgUpgradeSelected == "1"
    Call orgtreeCloseForUpgrade
    Pop $0
    ${if} $0 != "1"
      !insertmacro OrgQuit
    ${endif}
    ${elseif} $installMode == "CurrentUser"
    !insertmacro IS_POWERSHELL_AVAILABLE
    !insertmacro _CHECK_APP_RUNNING
  ${endif}
  !else
    # The uninstaller has no upgrade page/helper functions. Preserve its
    # existing current-user running-app check and keep all installer-only
    # Call targets out of the uninstaller section at compile time.
    ${if} $installMode == "CurrentUser"
      !insertmacro IS_POWERSHELL_AVAILABLE
      !insertmacro _CHECK_APP_RUNNING
    ${endif}
  !endif
!macroend
!macro orgtreeRemoveLegacyShortcuts
  # `$SMPROGRAMS` follows the active shell context.  Select each context
  # explicitly so an all-users upgrade also cleans the installing user's old
  # link, then restore the context used by the install section.
  ${if} $installMode == "all"
    SetShellVarContext all
    Delete "$SMPROGRAMS\Orgtree v2.lnk"
    Delete "$SMPROGRAMS\Orgtree\Orgtree v2.lnk"
    SetShellVarContext current
    Delete "$SMPROGRAMS\Orgtree v2.lnk"
    Delete "$SMPROGRAMS\Orgtree\Orgtree v2.lnk"
    SetShellVarContext all
  ${else}
    SetShellVarContext current
    Delete "$SMPROGRAMS\Orgtree v2.lnk"
    Delete "$SMPROGRAMS\Orgtree\Orgtree v2.lnk"
  ${endif}
!macroend
# MICROSOFT VISUAL C++ RUNTIME (user 2026-11-12). The bundled PostgreSQL ships no
# runtime of its own, and on a PC whose runtime is missing or too old Setup used
# to succeed and the database then failed at every start. tools/vc-runtime.ps1
# holds the minimum and how it was measured; it downloads Microsoft's own
# redistributable only when needed, checks its signature before running it and
# measures the runtime again afterwards.
#
# A SILENT RUN ONLY CHECKS. Microsoft's installer asks for administrator
# approval by itself, and an approval prompt out of nowhere during a background
# update is not something Setup may cause; the result is logged, and the
# application's own database-start error names the runtime.
#
# NEVER STOPS THE INSTALLATION. The files are already in place when this runs;
# a failure here is a warning with the download link, and the durable log line.
# Two macros, as BootResult is separate from its launch, so the inert test
# (tests/vc-runtime.test.mjs) runs the real result handling on synthetic results.
!macro VcRuntimeRun
  InitPluginsDir
  File /oname=$PLUGINSDIR\vc-runtime.ps1 "${PROJECT_DIR}\tools\vc-runtime.ps1"
  File /oname=$PLUGINSDIR\ensure-vc-runtime.ps1 "${PROJECT_DIR}\tools\ensure-vc-runtime.ps1"
  DetailPrint "Checking the Microsoft Visual C++ runtime..."
  ${if} ${Silent}
    nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\ensure-vc-runtime.ps1" -WorkDir "$PLUGINSDIR" -CheckOnly'
  ${else}
    nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\ensure-vc-runtime.ps1" -WorkDir "$PLUGINSDIR"'
  ${endif}
!macroend
!macro VcRuntimeResult
  Exch $0
  Exch
  Exch $1
  Push $2
  Push $3
  # bounded, as BootResult's is: the helper prints one line, a failing PowerShell may print many
  StrCpy $1 $1 400
  !insertmacro OrgLog "vc-runtime" "exit=$0; $1"
  StrCpy $2 $1 3
  StrCpy $3 $1 10
  ${if} $0 == "0"
  ${andif} $2 == "ok|"
    DetailPrint "The Microsoft Visual C++ runtime is recent enough."
  ${elseif} $0 == "0"
  ${andif} $3 == "installed|"
    DetailPrint "The Microsoft Visual C++ runtime was updated."
  ${else}
    DetailPrint "The Microsoft Visual C++ runtime needs attention: $1"
    !insertmacro OrgLog "vc-runtime-warning" "the database may not start until the runtime is installed"
    MessageBox MB_OK|MB_ICONEXCLAMATION "Orgtree is installed, but its database needs a newer Microsoft Visual C++ runtime than this PC has, and Setup could not install it.$\r$\n$\r$\n$1$\r$\n$\r$\nOrgtree's database will not start until the runtime is installed. Download it from Microsoft, install it, then start Orgtree:$\r$\nhttps://aka.ms/vs/17/release/vc_redist.x64.exe" /SD IDOK
  ${endif}
  Pop $3
  Pop $2
  Pop $1
  Pop $0
!macroend
!macro customInstall
  !ifndef ORGTREE_DEV_CHANNEL
  ${if} $installMode == "all"
  ${andif} $OrgPrevPerUserAltAdmin == "1"
    # Under alternate-admin UAC, `SetShellVarContext current` points at the
    # approving administrator's Start Menu rather than the invoking user's.
    # Clean only the all-users legacy shortcuts here; any prior per-user
    # shortcuts for the invoking user were cleaned under their outer token.
    SetShellVarContext all
    Delete "$SMPROGRAMS\Orgtree v2.lnk"
    Delete "$SMPROGRAMS\Orgtree\Orgtree v2.lnk"
  ${else}
    !insertmacro orgtreeRemoveLegacyShortcuts
  ${endif}
  !endif
  !ifndef ORGTREE_DEV_CHANNEL
  ${if} $installMode == "all"
    ${if} $OrgPrevPerUserDir != ""
      ${if} $OrgPrevPerUserAltAdmin != "1"
        Call orgtreeRemovePerUserShortcutsHere
        SetShellVarContext all
      ${endif}
      StrCpy $R0 "$INSTDIR\${APP_EXECUTABLE_FILENAME}"
      StrCpy $0 "not-run"
      StrCpy $1 "per-user Run update helper did not run"
      ${if} ${UAC_IsInnerInstance}
        !insertmacro UAC_AsUser_Call Function orgtreeUpdatePrevPerUserRunExec ${UAC_SYNCREGISTERS}
      ${else}
        Call orgtreeUpdatePrevPerUserRunExec
      ${endif}
      StrCpy $1 $1 640
      !insertmacro OrgLog "prev-peruser-run" "exit=$0; $1"
    ${endif}
    !insertmacro BootHelpers
    StrCpy $OrgBootAction "Register"
    nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\register-boot-engine.ps1" -Action Register -InstallMode all -InstallDir "$INSTDIR" -DeferStart'
    !insertmacro BootResult
  ${endif}
  !endif
  # This marker is written only after the normal registry/install work has
  # succeeded. It lets the next installer recognize this exact V2 contract;
  # older installs without it safely take the full setup path.
  WriteRegStr SHELL_CONTEXT "${INSTALL_REGISTRY_KEY}" OrgtreeUpgradeMetadata "1"
  WriteRegStr SHELL_CONTEXT "${UNINSTALL_REGISTRY_KEY}" OrgtreeUpgradeMetadata "1"
  !ifndef ORGTREE_DEV_CHANNEL
  # Register .mailhub-invite under OpenWithProgids so Orgtree appears in
  # "Open with" and opens double-clicked invite files without forcing or
  # overwriting the OS default (USER 2026-12-15 mee4bf758c437).
  WriteRegStr SHELL_CONTEXT "Software\Classes\Orgtree.MailhubInvite" "" "Mail hub invite"
  WriteRegStr SHELL_CONTEXT "Software\Classes\Orgtree.MailhubInvite\DefaultIcon" "" "$INSTDIR\${APP_EXECUTABLE_FILENAME},0"
  WriteRegStr SHELL_CONTEXT "Software\Classes\Orgtree.MailhubInvite\shell\open\command" "" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}" "%1"'
  WriteRegStr SHELL_CONTEXT "Software\Classes\.mailhub-invite\OpenWithProgids" "Orgtree.MailhubInvite" ""
  # Invites to another computer's Orgtree (USER 2026-12-29 m8604b4a460f3). Nothing but Orgtree opens these two, so
  # it is their default too.
  WriteRegStr SHELL_CONTEXT "Software\Classes\Orgtree.OrgInvite" "" "Orgtree invite (org access)"
  WriteRegStr SHELL_CONTEXT "Software\Classes\Orgtree.OrgInvite\DefaultIcon" "" "$INSTDIR\${APP_EXECUTABLE_FILENAME},0"
  WriteRegStr SHELL_CONTEXT "Software\Classes\Orgtree.OrgInvite\shell\open\command" "" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}" "%1"'
  WriteRegStr SHELL_CONTEXT "Software\Classes\.org-invite" "" "Orgtree.OrgInvite"
  WriteRegStr SHELL_CONTEXT "Software\Classes\.org-invite\OpenWithProgids" "Orgtree.OrgInvite" ""
  WriteRegStr SHELL_CONTEXT "Software\Classes\Orgtree.OrgtreeInvite" "" "Orgtree invite (full access)"
  WriteRegStr SHELL_CONTEXT "Software\Classes\Orgtree.OrgtreeInvite\DefaultIcon" "" "$INSTDIR\${APP_EXECUTABLE_FILENAME},0"
  WriteRegStr SHELL_CONTEXT "Software\Classes\Orgtree.OrgtreeInvite\shell\open\command" "" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}" "%1"'
  WriteRegStr SHELL_CONTEXT "Software\Classes\.orgtree-invite" "" "Orgtree.OrgtreeInvite"
  WriteRegStr SHELL_CONTEXT "Software\Classes\.orgtree-invite\OpenWithProgids" "Orgtree.OrgtreeInvite" ""
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
  !endif
  !ifndef ORGTREE_DEV_CHANNEL
  ${if} $installMode == "all"
    StrCpy $OrgBootAction "Commit"
    nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\register-boot-engine.ps1" -Action Commit -InstallMode all -InstallDir "$INSTDIR"'
    !insertmacro BootResult
    StrCpy $OrgBootPending "0"
  ${endif}
  !endif
  !insertmacro VcRuntimeRun
  !insertmacro VcRuntimeResult
  # The one line that says the files and registry work actually completed. Its
  # ABSENCE after the earlier stages is the shape of the reported incident.
  !insertmacro OrgLog "install-complete" "files and registry written for [$INSTDIR] at version ${VERSION}"
!macroend
!macro customUnInstall
  !ifdef ORGTREE_DEV_CHANNEL
    # A dev build can only ever have installed per-user (the guard refuses the
    # other mode), so only the per-user running-app check applies here.
    ${if} $installMode == "CurrentUser"
      Call un.checkAppRunning
    ${endif}
  !else
  ${if} $installMode == "all"
    !insertmacro BootHelpers
    ${if} ${isUpdated}
      StrCpy $2 "Stop"
    ${else}
      StrCpy $2 "Remove"
    ${endif}
    # Bundled hook precedes atomicRMDir / RMDir. Stop timeout aborts removal.
    nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\unregister-boot-engine.ps1" -Action $2 -InstallMode all -InstallDir "$INSTDIR"'
    !insertmacro BootResult
  ${elseif} $installMode == "CurrentUser"
    # Silent un.onInit runs before initMultiUser. Check here with known mode.
    Call un.checkAppRunning
  ${endif}
  ${unless} ${isUpdated}
    DeleteRegValue SHELL_CONTEXT "Software\Classes\.mailhub-invite\OpenWithProgids" "Orgtree.MailhubInvite"
    DeleteRegKey SHELL_CONTEXT "Software\Classes\Orgtree.MailhubInvite"
    ReadRegStr $R0 SHELL_CONTEXT "Software\Classes\.org-invite" ""
    ${if} $R0 == "Orgtree.OrgInvite"
      DeleteRegValue SHELL_CONTEXT "Software\Classes\.org-invite" ""
    ${endif}
    DeleteRegValue SHELL_CONTEXT "Software\Classes\.org-invite\OpenWithProgids" "Orgtree.OrgInvite"
    DeleteRegKey SHELL_CONTEXT "Software\Classes\Orgtree.OrgInvite"
    ReadRegStr $R0 SHELL_CONTEXT "Software\Classes\.orgtree-invite" ""
    ${if} $R0 == "Orgtree.OrgtreeInvite"
      DeleteRegValue SHELL_CONTEXT "Software\Classes\.orgtree-invite" ""
    ${endif}
    DeleteRegValue SHELL_CONTEXT "Software\Classes\.orgtree-invite\OpenWithProgids" "Orgtree.OrgtreeInvite"
    DeleteRegKey SHELL_CONTEXT "Software\Classes\Orgtree.OrgtreeInvite"
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
  ${endunless}
  !endif
!macroend
!endif
