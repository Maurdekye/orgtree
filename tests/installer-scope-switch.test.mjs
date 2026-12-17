// Inert compiled-NSIS + PowerShell 5.1 tests for switching an existing
// per-user Orgtree installation to all-users ("Anyone who uses this computer").
//
// Docket: installer-switching-an-existing-per-user-install
//
// Nothing here runs a real installer, triggers UAC, writes a live registry key,
// modifies a Windows Scheduled Task, opens a GUI window, or touches a live
// Orgtree installation. Every NSIS executable runs silently with RequestExecutionLevel
// user, stubbed UAC/nsDialogs/nsExec/ExecWait boundaries, and temp-dir files.
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import test from 'node:test'
import { spawnSync } from 'node:child_process'

const root = path.resolve(import.meta.dirname, '..')
const nshPath = path.join(root, 'build/installer.nsh')
const runHelperPath = path.join(root, 'tools/update-peruser-run-entry.ps1')
const docsPath = path.join(root, 'docs/windows-release.md')
const compiler = path.resolve(
  process.env.ORGTREE_MAKENSIS ||
    path.join(
      process.env.LOCALAPPDATA || '',
      'electron-builder/Cache/nsis-3.0.4.1/nsis-3.0.4.1-1mx3n/makensis.exe',
    ),
)
const mui = path.join(path.dirname(compiler), 'Contrib', 'Modern UI 2', 'MUI2.nsh')
const ps51 = path.join(process.env.SystemRoot || 'C:\\Windows', 'System32/WindowsPowerShell/v1.0/powershell.exe')

function readNsh() {
  return fs.readFileSync(nshPath, 'utf8')
}

function extractMacro(source, name, optional = false) {
  const match = source.match(new RegExp(`^!macro ${name}(?:[ \\t]+[^\\r\\n]*)?\\r?\\n[\\s\\S]*?^!macroend`, 'm'))
  if (!match) {
    if (optional) return null
    assert.fail(`!macro ${name} not found in build/installer.nsh`)
  }
  return match[0]
}

function extractFunction(source, name) {
  const escaped = name.replaceAll('.', '\\.')
  const match = source.match(new RegExp(`^[ \\t]*Function ${escaped}\\r?\\n[\\s\\S]*?^[ \\t]*FunctionEnd`, 'm'))
  assert.ok(match, `Function ${name} not found in build/installer.nsh`)
  return match[0]
}

function extractSection(source, name) {
  const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  const match = source.match(new RegExp(`^[ \\t]*Section "${escaped}"\\r?\\n[\\s\\S]*?^[ \\t]*SectionEnd`, 'm'))
  assert.ok(match, `Section "${name}" not found in build/installer.nsh`)
  return match[0]
}

function nsisEsc(str) {
  return String(str).replace(/\$/g, '$$').replace(/"/g, '$\\"')
}

function compileAndRun(dir, name, nsi) {
  assert.ok(fs.existsSync(compiler), `NSIS compiler not found at ${compiler}; set ORGTREE_MAKENSIS`)
  const nsiFile = path.join(dir, `${name}.nsi`)
  const exeFile = path.join(dir, `${name}.exe`)
  fs.writeFileSync(nsiFile, nsi, 'utf8')
  const compiled = spawnSync(compiler, ['/V2', nsiFile], {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 30000,
  })
  assert.equal(
    compiled.status,
    0,
    `${name} failed to compile:\n${compiled.stdout || ''}${compiled.stderr || ''}`,
  )
  const ran = spawnSync(exeFile, ['/S'], {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 30000,
  })
  assert.equal(ran.error, undefined, `${name} spawn error: ${ran.error?.message}`)
  assert.equal(ran.signal, null, `${name} terminated by signal ${ran.signal}`)
  return { status: ran.status, stdout: ran.stdout || '', stderr: ran.stderr || '' }
}

// Substitute live registry/dialog/shell/process boundaries in an extracted NSIS
// snippet so the fixture executes real production control flow with zero live
// OS side effects.
function rewriteForInertPageFlow(snippet) {
  let out = snippet.replace(
    /ReadRegStr\s+(\S+)\s+(HKCU|HKLM)\s+"([^"]+)"\s+(\S+)/g,
    (_m, dest, hive, key, value) =>
      `Push "${hive}"\n    Push "${key}"\n    Push "${value}"\n    Call FixtureReadReg\n    Pop ${dest}`,
  )
  // Stub nsDialogs::Create / Show and NSD_* controls so no UI is ever created
  out = out.replace(/nsDialogs::Create\s+1018/g, 'Push "1001"')
  out = out.replace(/nsDialogs::Show/g, 'Call FixtureUpgradePageShown')
  out = out.replace(/\$\{NSD_CreateLabel\}\s+\S+\s+\S+\s+\S+\s+\S+\s+"([^"]*)"/g, (_m, text) =>
    `!insertmacro FixtureNote "LABEL|${text}"\n      Push "1002"`,
  )
  out = out.replace(/\$\{NSD_CreateButton\}\s+\S+\s+\S+\s+\S+\s+\S+\s+"([^"]*)"/g, (_m, text) =>
    `!insertmacro FixtureNote "BUTTON|${text}"\n      Push "1003"`,
  )
  out = out.replace(/\$\{NSD_OnClick\}\s+\S+\s+\S+/g, 'Nop')
  out = out.replace(/!insertmacro MUI_HEADER_TEXT\s+"[^"]*"\s+"[^"]*"/g, 'Nop')
  out = out.replace(/MessageBox\s+[^\r\n]+/g, 'Nop')
  return out
}

function makeTempFixture(t, prefix) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  return dir
}

// ---------------------------------------------------------------------------
// GROUP 1: Page 1 (Upgrade) -> Advanced setup -> All Users -> UAC -> Directory -> Finish
// ---------------------------------------------------------------------------
test('1A: per-user -> Advanced setup -> All Users -> UAC skips Upgrade page, keeps all-users scope, and Finish launches new exe', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const dir = makeTempFixture(t, 'orgtree-scope-page1a-')
  const perUserDir = path.join(dir, 'per-user')
  const allUsersDir = path.join(dir, 'all-users')
  fs.mkdirSync(perUserDir, { recursive: true })
  fs.mkdirSync(allUsersDir, { recursive: true })
  const perUserExe = path.join(perUserDir, 'Orgtree.exe')
  const perUserUninst = path.join(perUserDir, 'Uninstall Orgtree.exe')
  fs.writeFileSync(perUserExe, 'synthetic-per-user-exe')
  fs.writeFileSync(perUserUninst, 'synthetic-per-user-uninst')

  const source = readNsh()
  const vars = source
    .split(/\r?\n/)
    .filter((l) => /^Var (OrgUpgrade|OrgtreeUpgrade)/.test(l))
    .join('\n')
  const upgradeFns = rewriteForInertPageFlow(extractMacro(source, 'orgtreeUpgradeFunctions'))
  const welcome = rewriteForInertPageFlow(extractMacro(source, 'customWelcomePage'))
  const finish = rewriteForInertPageFlow(extractMacro(source, 'customFinishPage'))

  const commonHeader = ({ outFile, traceFile, isInner, isAdmin, hkcuPresent }) => `Unicode true
!include LogicLib.nsh
!include "${mui}"
Name "Orgtree scope page fixture"
OutFile "${outFile}"
RequestExecutionLevel user
SilentInstall silent
!define PRODUCT_NAME "Orgtree"
!define APP_EXECUTABLE_FILENAME "Orgtree.exe"
!define UNINSTALL_FILENAME "Uninstall Orgtree.exe"
!define UNINSTALL_REGISTRY_KEY "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{fixture-scope}"
!define INSTALL_REGISTRY_KEY "Software\\com.maurdekye.orgtree.fixture"
!macro _isUpdated _a _b _t _f
  StrCmp "0" "1" \`\${_t}\` \`\${_f}\`
!macroend
!define isUpdated \`"" isUpdated ""\`
!define orgtreeOriginalIsUpdated \`\${isUpdated}\`
${vars}
Var installMode
!macro FixtureNote text
  Push $R9
  FileOpen $R9 "${traceFile}" a
  FileSeek $R9 0 END
  FileWrite $R9 "\${text}$\\r$\\n"
  FileClose $R9
  Pop $R9
!macroend
!macro OrgLog stage detail
  !insertmacro FixtureNote "LOG|\${stage}|\${detail}"
!macroend
!macro _UAC_IsAdmin _a _b _t _f
  StrCmp "${isAdmin ? '1' : '0'}" "1" \`\${_t}\` \`\${_f}\`
!macroend
!define UAC_IsAdmin \`"" UAC_IsAdmin ""\`
!macro _UAC_IsInnerInstance _a _b _t _f
  StrCmp "${isInner ? '1' : '0'}" "1" \`\${_t}\` \`\${_f}\`
!macroend
!define UAC_IsInnerInstance \`"" UAC_IsInnerInstance ""\`
!macro _StubExecShellAsUser result exe verb args
  !insertmacro FixtureNote "FINISH_LAUNCH|\${exe}"
  StrCpy \`\${result}\` "ok"
!macroend
!define StdUtils.ExecShellAsUser \`!insertmacro _StubExecShellAsUser\`
!macro setInstallModePerAllUsers
  StrCpy $installMode all
  StrCpy $INSTDIR "${allUsersDir}"
  !insertmacro FixtureNote "MODE_SET|all|$INSTDIR"
!macroend
!macro setInstallModePerUser
  StrCpy $installMode CurrentUser
  StrCpy $INSTDIR "${perUserDir}"
  !insertmacro FixtureNote "MODE_SET|CurrentUser|$INSTDIR"
!macroend
Function FixtureReadReg
  Exch $R2 ; value
  Exch 1
  Exch $R1 ; key
  Exch 2
  Exch $R0 ; hive
  Push $R3
  StrCpy $R3 ""
  ${hkcuPresent ? `
  \${if} $R0 == "HKCU"
    \${if} $R2 == "DisplayName"
      StrCpy $R3 "Orgtree 4.11.1"
    \${elseif} $R2 == "InstallLocation"
      StrCpy $R3 "${perUserDir}"
    \${elseif} $R2 == "DisplayVersion"
      StrCpy $R3 "4.11.1"
    \${elseif} $R2 == "UninstallString"
      StrCpy $R3 '"${perUserUninst}" /currentuser'
    \${elseif} $R2 == "DisplayIcon"
      StrCpy $R3 "${perUserExe},0"
    \${elseif} $R2 == "OrgtreeUpgradeMetadata"
      StrCpy $R3 "1"
    \${endif}
  \${endif}
  ` : ''}
  Exch $R3
  Exch 3
  Pop $R1
  Pop $R0
  Pop $R2
FunctionEnd
Function FixtureUpgradePageShown
  !insertmacro FixtureNote "UPGRADE_PAGE_SHOWN|$OrgUpgradeInstallMode|$OrgUpgradeInstallDir"
FunctionEnd
${upgradeFns}
${welcome}
${finish}
!insertmacro customWelcomePage
!insertmacro customFinishPage
`

  // Phase 1: Outer unelevated instance — sees Upgrade page, chooses Advanced setup
  const outerTrace = path.join(dir, 'outer-trace.txt')
  const outerState = path.join(dir, 'outer-state.txt')
  compileAndRun(
    dir,
    'outer',
    `${commonHeader({
      outFile: path.join(dir, 'outer.exe'),
      traceFile: outerTrace,
      isInner: false,
      isAdmin: false,
      hkcuPresent: true,
    })}
Section
  StrCpy $installMode "CurrentUser"
  StrCpy $INSTDIR "${perUserDir}"
  Call orgtreeUpgradePageShow
  StrCpy $OrgUpgradeChoice "advanced"
  Call orgtreeUpgradePageLeave
  FileOpen $R8 "${outerState}" w
  FileWrite $R8 "$OrgUpgradeSelected|$OrgUpgradeChoice|$OrgUpgradeAvailable|$OrgUpgradeInstallMode|$OrgUpgradeInstallDir|$OrgUpgradeExe"
  FileClose $R8
SectionEnd
`,
  )
  const outerLines = fs.readFileSync(outerTrace, 'utf8').split(/\r?\n/).filter(Boolean)
  assert.ok(
    outerLines.some((l) => l.startsWith('UPGRADE_PAGE_SHOWN|CurrentUser|')),
    `outer must initially show Upgrade page for existing per-user install; trace:\n${outerLines.join('\n')}`,
  )
  const [sel, choice, avail, mode, uDir, uExe] = fs.readFileSync(outerState, 'utf8').split('|')
  assert.equal(sel, '0', 'Advanced setup must leave $OrgUpgradeSelected = 0')
  assert.equal(choice, 'advanced')

  // Phase 2A: Inner elevated instance right after UAC — test Page 1 (orgtreeUpgradePageShow)
  // Real inner .onInit runs preInit (inheriting outer globals) + initMultiUser (sets CurrentUser
  // because no /allusers CLI flag and split-token HKCU still exists), THEN Page 1 runs!
  const innerP1Trace = path.join(dir, 'inner-p1-trace.txt')
  compileAndRun(
    dir,
    'inner-p1',
    `${commonHeader({
      outFile: path.join(dir, 'inner-p1.exe'),
      traceFile: innerP1Trace,
      isInner: true,
      isAdmin: true,
      hkcuPresent: true,
    })}
Function .onInstFailed
  !insertmacro FixtureNote "PAGE1_SKIPPED_BY_ABORT"
FunctionEnd
Section
  StrCpy $installMode "CurrentUser"
  StrCpy $INSTDIR "${perUserDir}"
  StrCpy $OrgUpgradeSelected "${nsisEsc(sel)}"
  StrCpy $OrgUpgradeChoice "${nsisEsc(choice)}"
  StrCpy $OrgUpgradeAvailable "${nsisEsc(avail)}"
  StrCpy $OrgUpgradeInstallMode "${nsisEsc(mode)}"
  StrCpy $OrgUpgradeInstallDir "${nsisEsc(uDir)}"
  StrCpy $OrgUpgradeExe "${nsisEsc(uExe)}"
  Call orgtreeUpgradePageShow
  !insertmacro FixtureNote "PAGE1_DID_NOT_ABORT"
SectionEnd
`,
  )
  const innerP1Lines = fs.readFileSync(innerP1Trace, 'utf8').split(/\r?\n/).filter(Boolean)
  assert.ok(
    !innerP1Lines.some((l) => l.startsWith('UPGRADE_PAGE_SHOWN|')),
    `elevated inner instance must NOT re-display Upgrade page with current-user scope after UAC; trace:\n${innerP1Lines.join('\n')}`,
  )
  assert.ok(
    innerP1Lines.includes('PAGE1_SKIPPED_BY_ABORT'),
    `elevated inner Page 1 must Abort to advance straight to MultiUser.InstallModePre; trace:\n${innerP1Lines.join('\n')}`,
  )

  // Phase 2B: Inner Page 2 (multiUserUi.nsh:32-37) -> Directory (skipPageIfUpdated) -> Finish
  const innerP2Trace = path.join(dir, 'inner-p2-trace.txt')
  const claimPath = path.join(dir, 'finish.launch-claim')
  compileAndRun(
    dir,
    'inner-p2',
    `${commonHeader({
      outFile: path.join(dir, 'inner-p2.exe'),
      traceFile: innerP2Trace,
      isInner: true,
      isAdmin: true,
      hkcuPresent: true,
    })}
Section
  StrCpy $installMode "CurrentUser"
  StrCpy $INSTDIR "${perUserDir}"
  StrCpy $OrgUpgradeSelected "${nsisEsc(sel)}"
  StrCpy $OrgUpgradeChoice "${nsisEsc(choice)}"
  StrCpy $OrgUpgradeAvailable "${nsisEsc(avail)}"
  StrCpy $OrgUpgradeInstallMode "${nsisEsc(mode)}"
  StrCpy $OrgUpgradeInstallDir "${nsisEsc(uDir)}"
  StrCpy $OrgUpgradeExe "${nsisEsc(uExe)}"
  ; Real MultiUser.InstallModePre (multiUserUi.nsh:32-37)
  \${if} \${UAC_IsInnerInstance}
  \${andIf} \${UAC_IsAdmin}
    !insertmacro setInstallModePerAllUsers
  \${endif}
  ; Real Directory page skip guard (assistedInstaller.nsh:25 uses redefined isUpdated)
  \${ifNot} \${isUpdated}
    !insertmacro FixtureNote "DIRECTORY_SHOWN|$installMode|$INSTDIR"
  \${else}
    !insertmacro FixtureNote "DIRECTORY_SKIPPED|$installMode|$INSTDIR"
  \${endif}
  ; Real Finish launch action (build/installer.nsh:861)
  StrCpy $OrgUpgradeRelaunchClaim "${claimPath}"
  StrCpy $OrgUpgradeRelaunchAcknowledged "0"
  Call orgtreeFinishPageRun
SectionEnd
`,
  )
  const innerP2Lines = fs.readFileSync(innerP2Trace, 'utf8').split(/\r?\n/).filter(Boolean)
  assert.ok(
    innerP2Lines.includes(`DIRECTORY_SHOWN|all|${allUsersDir}`),
    `Directory page must show all-users destination after UAC; trace:\n${innerP2Lines.join('\n')}`,
  )
  const expectedNewExe = path.join(allUsersDir, 'Orgtree.exe')
  assert.ok(
    innerP2Lines.includes(`FINISH_LAUNCH|${expectedNewExe}`),
    `Finish launch must target new all-users exe (${expectedNewExe}), not stale per-user exe; trace:\n${innerP2Lines.join('\n')}`,
  )
})

function runPage1Control(t, name, { isInner, body }) {
  const dir = makeTempFixture(t, `orgtree-scope-${name}-`)
  const perUserDir = path.join(dir, 'per-user')
  fs.mkdirSync(perUserDir, { recursive: true })
  const perUserExe = path.join(perUserDir, 'Orgtree.exe')
  const perUserUninst = path.join(perUserDir, 'Uninstall Orgtree.exe')
  fs.writeFileSync(perUserExe, 'exe')
  fs.writeFileSync(perUserUninst, 'uninst')

  const source = readNsh()
  const vars = source
    .split(/\r?\n/)
    .filter((l) => /^Var (OrgUpgrade|OrgtreeUpgrade)/.test(l))
    .join('\n')
  const upgradeFns = rewriteForInertPageFlow(extractMacro(source, 'orgtreeUpgradeFunctions'))
  const welcome = rewriteForInertPageFlow(extractMacro(source, 'customWelcomePage'))
  const traceFile = path.join(dir, `${name}-trace.txt`)

  const nsi = `Unicode true
!include LogicLib.nsh
!include "${mui}"
Name "Orgtree scope regression fixture"
OutFile "${path.join(dir, `${name}.exe`)}"
RequestExecutionLevel user
SilentInstall silent
!define PRODUCT_NAME "Orgtree"
!define APP_EXECUTABLE_FILENAME "Orgtree.exe"
!define UNINSTALL_FILENAME "Uninstall Orgtree.exe"
!define UNINSTALL_REGISTRY_KEY "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{fixture-scope}"
!define INSTALL_REGISTRY_KEY "Software\\com.maurdekye.orgtree.fixture"
!macro _isUpdated _a _b _t _f
  StrCmp "0" "1" \`\${_t}\` \`\${_f}\`
!macroend
!define isUpdated \`"" isUpdated ""\`
!define orgtreeOriginalIsUpdated \`\${isUpdated}\`
${vars}
Var installMode
!macro FixtureNote text
  Push $R9
  FileOpen $R9 "${traceFile}" a
  FileSeek $R9 0 END
  FileWrite $R9 "\${text}$\\r$\\n"
  FileClose $R9
  Pop $R9
!macroend
!macro OrgLog stage detail
!macroend
!macro _UAC_IsAdmin _a _b _t _f
  StrCmp "${isInner ? '1' : '0'}" "1" \`\${_t}\` \`\${_f}\`
!macroend
!define UAC_IsAdmin \`"" UAC_IsAdmin ""\`
!macro _UAC_IsInnerInstance _a _b _t _f
  StrCmp "${isInner ? '1' : '0'}" "1" \`\${_t}\` \`\${_f}\`
!macroend
!define UAC_IsInnerInstance \`"" UAC_IsInnerInstance ""\`
Function orgtreePrepareUpgradeRelaunch
  StrCpy $OrgUpgradeRelaunchPrepared "1"
FunctionEnd
Function FixtureReadReg
  Exch $R2
  Exch 1
  Exch $R1
  Exch 2
  Exch $R0
  Push $R3
  StrCpy $R3 ""
  \${if} $R0 == "HKCU"
    \${if} $R2 == "DisplayName"
      StrCpy $R3 "Orgtree 4.11.1"
    \${elseif} $R2 == "InstallLocation"
      StrCpy $R3 "${perUserDir}"
    \${elseif} $R2 == "DisplayVersion"
      StrCpy $R3 "4.11.1"
    \${elseif} $R2 == "UninstallString"
      StrCpy $R3 '"${perUserUninst}" /currentuser'
    \${elseif} $R2 == "DisplayIcon"
      StrCpy $R3 "${perUserExe},0"
    \${elseif} $R2 == "OrgtreeUpgradeMetadata"
      StrCpy $R3 "1"
    \${endif}
  \${endif}
  Exch $R3
  Exch 3
  Pop $R1
  Pop $R0
  Pop $R2
FunctionEnd
Function FixtureUpgradePageShown
  !insertmacro FixtureNote "UPGRADE_PAGE_SHOWN"
FunctionEnd
${upgradeFns}
${welcome}
!insertmacro customWelcomePage
Function .onInstFailed
  !insertmacro FixtureNote "ABORTED"
FunctionEnd
Section
${body}
SectionEnd
`
  compileAndRun(dir, name, nsi)
  return fs.existsSync(traceFile)
    ? fs.readFileSync(traceFile, 'utf8').split(/\r?\n/).filter(Boolean)
    : []
}

test('1B: control — unelevated Back from Page 2 to Page 1 still shows Upgrade page', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const backLines = runPage1Control(t, 'unelevated-back', {
    isInner: false,
    body: `
  Call orgtreeUpgradePageShow
  StrCpy $OrgUpgradeChoice "advanced"
  Call orgtreeUpgradePageLeave
  Call orgtreeUpgradePageShow
  !insertmacro FixtureNote "BACK_SUCCEEDED"
`,
  })
  assert.equal(
    backLines.filter((l) => l === 'UPGRADE_PAGE_SHOWN').length,
    2,
    `unelevated Back from Page 2 must re-show Upgrade page; trace:\n${backLines.join('\n')}`,
  )
  assert.ok(backLines.includes('BACK_SUCCEEDED'))
})

test('1C: control — inner elevated all-users Upgrade still skips Page 1', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const upgradeLines = runPage1Control(t, 'upgrade-inner', {
    isInner: true,
    body: `
  StrCpy $OrgUpgradeSelected "1"
  StrCpy $OrgUpgradeChoice "upgrade"
  StrCpy $OrgUpgradeInstallMode "all"
  Call orgtreeUpgradePageShow
  !insertmacro FixtureNote "DID_NOT_SKIP"
`,
  })
  assert.ok(upgradeLines.includes('ABORTED'))
  assert.ok(!upgradeLines.includes('UPGRADE_PAGE_SHOWN'))
})

test('1D: standard Next opt-out on Page 1 clears stale $OrgUpgradeExe', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const nextLines = runPage1Control(t, 'next-optout', {
    isInner: false,
    body: `
  Call orgtreeUpgradePageShow
  StrCpy $OrgUpgradeChoice ""
  Call orgtreeUpgradePageLeave
  !insertmacro FixtureNote "NEXT_CHOICE=[$OrgUpgradeChoice]"
  !insertmacro FixtureNote "NEXT_SELECTED=[$OrgUpgradeSelected]"
  !insertmacro FixtureNote "NEXT_EXE=[$OrgUpgradeExe]"
`,
  })
  assert.ok(nextLines.includes('NEXT_CHOICE=[advanced]'))
  assert.ok(nextLines.includes('NEXT_SELECTED=[0]'))
  assert.ok(
    nextLines.includes('NEXT_EXE=[]'),
    `standard Next opt-out must clear stale $OrgUpgradeExe; trace:\n${nextLines.join('\n')}`,
  )
})

// ---------------------------------------------------------------------------
// GROUP 2: Section "-Orgtree boot preflight" + customUnInstallCheckCurrentUser + customInstall
// ---------------------------------------------------------------------------
function rewriteForInertInstallFlow(snippet) {
  return snippet
    .split(/\r?\n/)
    .map((line) => {
      if (/^[ \t]*(?:#|;)/.test(line)) return line
      let out = line
      // Route nsExec::ExecToStack to FixtureNsExec (no real PowerShell / task / process work)
      out = out.replace(
        /nsExec::ExecToStack\s+'([^']+)'/g,
        (_m, cmd) => `Push '${cmd}'\n  Call FixtureNsExec`,
      )
      out = out.replace(
        /nsExec::ExecToStack\s+"([^"]+)"/g,
        (_m, cmd) => `Push "${cmd}"\n  Call FixtureNsExec`,
      )
      // Route ExecWait to FixtureExecWait (no real uninstaller binary spawned)
      out = out.replace(
        /ExecWait\s+'([^']+)'\s+(\S+)/g,
        (_m, cmd, outVar) => `Push '${cmd}'\n  Call FixtureExecWait\n  Pop ${outVar}`,
      )
      out = out.replace(
        /ExecWait\s+"([^"]+)"\s+(\S+)/g,
        (_m, cmd, outVar) => `Push "${cmd}"\n  Call FixtureExecWait\n  Pop ${outVar}`,
      )
      // Route CopyFiles to a harmless check + log (no real copy needed in inert ExecWait fixture)
      out = out.replace(
        /CopyFiles\s+\/SILENT\s+"([^"]+)"\s+"([^"]+)"/g,
        (_m, src, dst) => `!insertmacro FixtureNote "COPY|${src}|${dst}"`,
      )
      // Route HKCU ReadRegStr to FixtureReadHkcu
      out = out.replace(
        /ReadRegStr\s+(\S+)\s+HKCU\s+"([^"]+)"\s+(\S+)/g,
        (_m, dest, key, val) => `Push "${key}"\n  Push "${val}"\n  Call FixtureReadHkcu\n  Pop ${dest}`,
      )
      // Route WriteRegStr to log only. Each argument may be double-quoted, single-quoted or bare
      // (the .mailhub-invite OpenWithProgids block uses an empty "" value and a single-quoted
      // command line), so unquote every token and escape inner double quotes for the note.
      const regToken = `("(?:[^"]*)"|'(?:[^']*)'|\\S+)`
      const unquote = (token) => (/^(["']).*\1$/.test(token) ? token.slice(1, -1) : token)
      const noteArg = (token) => unquote(token).replace(/"/g, '$\\"')
      out = out.replace(
        new RegExp(`WriteRegStr\\s+(\\S+)\\s+${regToken}\\s+${regToken}\\s+${regToken}`, 'g'),
        (_m, hive, key, val, data) =>
          `!insertmacro FixtureNote "WRITEREG|${hive}|${noteArg(key)}|${noteArg(val)}|${noteArg(data)}"`,
      )
      out = out.replace(
        new RegExp(`DeleteReg(Value|Key)\\s+(\\S+)\\s+${regToken}(?:\\s+${regToken})?`, 'g'),
        (_m, kind, hive, key, val) =>
          `!insertmacro FixtureNote "DELETEREG${kind.toUpperCase()}|${hive}|${noteArg(key)}|${val ? noteArg(val) : ''}"`,
      )
      // The shell change notification is a real system broadcast: keep it inert.
      out = out.replace(
        /System::Call\s+'shell32::SHChangeNotify\([^']*\)'/g,
        '!insertmacro FixtureNote "SHCHANGENOTIFY"',
      )
      // Route SetShellVarContext to track active context in $FixtureShellCtx
      out = out.replace(
        /SetShellVarContext\s+(all|current)/g,
        (_m, ctx) => `StrCpy $FixtureShellCtx "${ctx}"\n  !insertmacro FixtureNote "SHELL_CTX|${ctx}"`,
      )
      // Route shortcut Delete / RMDir to real temp files in our fixture sandbox
      out = out.replace(
        /Delete\s+"\$DESKTOP\\([^"]+)"/g,
        (_m, rel) => `Push "DESKTOP"\n  Push "${rel}"\n  Call FixtureDeleteShortcut`,
      )
      out = out.replace(
        /Delete\s+"\$SMPROGRAMS\\([^"]+)"/g,
        (_m, rel) => `Push "SMPROGRAMS"\n  Push "${rel}"\n  Call FixtureDeleteShortcut`,
      )
      out = out.replace(
        /RMDir\s+"\$SMPROGRAMS\\([^"]+)"/g,
        (_m, rel) => `Push "SMPROGRAMS"\n  Push "${rel}"\n  Call FixtureRmdirShortcut`,
      )
      // Route MessageBox to log + automatic /SD default jump (zero GUI dialogs)
      out = out.replace(
        /MessageBox\s+MB_RETRYCANCEL\|MB_ICONEXCLAMATION\s+"([^"]+)"\s+\/SD\s+IDCANCEL\s+IDRETRY\s+(\S+)\s+IDCANCEL\s+(\S+)/g,
        (_m, text, _retry, cancel) => `!insertmacro FixtureNote "MSGBOX_RETRYCANCEL|${text}"\n  Goto ${cancel}`,
      )
      out = out.replace(
        /MessageBox\s+MB_OK\|[^\r\n]+/g,
        '!insertmacro FixtureNote "MSGBOX_OK"',
      )
      // Remove real SetRegView so fixture stays inert
      out = out.replace(/SetRegView\s+\S+/g, 'Nop')
      return out
    })
    .join('\n')
}

function runInstallTransitionCase(t, name, opts) {
  const dir = makeTempFixture(t, `orgtree-scope-inst-${name}-`)
  const perUserDir = path.join(dir, 'per-user')
  const adminPerUserDir = path.join(dir, 'admin-per-user')
  const allUsersDir = path.join(dir, 'all-users')
  const desktopUser = path.join(dir, 'desktop-user')
  const desktopAdmin = path.join(dir, 'desktop-admin')
  const desktopAll = path.join(dir, 'desktop-all')
  const smUser = path.join(dir, 'sm-user')
  const smAdmin = path.join(dir, 'sm-admin')
  const smAll = path.join(dir, 'sm-all')
  for (const d of [
    perUserDir,
    adminPerUserDir,
    allUsersDir,
    desktopUser,
    desktopAdmin,
    desktopAll,
    path.join(smUser, 'Orgtree'),
    path.join(smAdmin, 'Orgtree'),
    path.join(smAll, 'Orgtree'),
  ]) {
    fs.mkdirSync(d, { recursive: true })
  }

  const perUserExe = path.join(perUserDir, 'Orgtree.exe')
  const perUserUninst = path.join(perUserDir, 'Uninstall Orgtree.exe')
  const adminPerUserExe = path.join(adminPerUserDir, 'Orgtree.exe')
  const adminPerUserUninst = path.join(adminPerUserDir, 'Uninstall Orgtree.exe')
  const perUserPresent = opts.perUserPresent !== false
  const adminPerUserPresent = opts.adminPerUserPresent === true
  const uninstallerPresent = opts.uninstallerPresent !== false
  if (perUserPresent) {
    fs.writeFileSync(perUserExe, 'synthetic-per-user-exe')
    if (uninstallerPresent) fs.writeFileSync(perUserUninst, 'synthetic-per-user-uninst')
  }
  if (adminPerUserPresent) {
    fs.writeFileSync(adminPerUserExe, 'synthetic-admin-per-user-exe')
    fs.writeFileSync(adminPerUserUninst, 'synthetic-admin-per-user-uninst')
  }

  // Create synthetic shortcuts in user, separate-admin, and all-users temp dirs
  const userDesktopLnk = path.join(desktopUser, 'Orgtree.lnk')
  const userSmLnk = path.join(smUser, 'Orgtree', 'Orgtree.lnk')
  const userLegacyLnk = path.join(smUser, 'Orgtree v2.lnk')
  const adminDesktopLnk = path.join(desktopAdmin, 'Orgtree.lnk')
  const adminSmLnk = path.join(smAdmin, 'Orgtree', 'Orgtree.lnk')
  const adminLegacyLnk = path.join(smAdmin, 'Orgtree v2.lnk')
  const allDesktopLnk = path.join(desktopAll, 'Orgtree.lnk')
  const allSmLnk = path.join(smAll, 'Orgtree', 'Orgtree.lnk')
  if (perUserPresent) {
    fs.writeFileSync(userDesktopLnk, 'user-desktop-shortcut')
    fs.writeFileSync(userSmLnk, 'user-sm-shortcut')
    fs.writeFileSync(userLegacyLnk, 'user-legacy-shortcut')
  }
  if (adminPerUserPresent) {
    fs.writeFileSync(adminDesktopLnk, 'admin-desktop-shortcut')
    fs.writeFileSync(adminSmLnk, 'admin-sm-shortcut')
    fs.writeFileSync(adminLegacyLnk, 'admin-legacy-shortcut')
  }
  fs.writeFileSync(allDesktopLnk, 'all-desktop-shortcut')
  fs.writeFileSync(allSmLnk, 'all-sm-shortcut')

  const traceFile = path.join(dir, 'trace.txt')
  const outerHkcuMarker = path.join(dir, 'outer-hkcu-install-loc.txt')
  const innerHkcuMarker = path.join(dir, 'inner-hkcu-install-loc.txt')
  if (perUserPresent) {
    fs.writeFileSync(outerHkcuMarker, perUserDir)
    if (!opts.altAdmin) fs.writeFileSync(innerHkcuMarker, perUserDir)
  }
  if (opts.altAdmin && adminPerUserPresent) {
    fs.writeFileSync(innerHkcuMarker, adminPerUserDir)
  }

  const source = readNsh()
  const bootPreflight = rewriteForInertInstallFlow(extractSection(source, '-Orgtree boot preflight'))
  const customCheckAppRunning = rewriteForInertInstallFlow(extractMacro(source, 'customCheckAppRunning'))
  const customInstall = rewriteForInertInstallFlow(extractMacro(source, 'customInstall'))
  const bootResult = rewriteForInertInstallFlow(extractMacro(source, 'BootResult'))
  const orgLog = extractMacro(source, 'OrgLog')
  const orgQuit = extractMacro(source, 'OrgQuit')
  const restoreBoot = rewriteForInertInstallFlow(extractFunction(source, 'orgtreeRestoreBootTasks'))
  const removeLegacy = rewriteForInertInstallFlow(extractMacro(source, 'orgtreeRemoveLegacyShortcuts'))
  const prevFnsRaw = extractMacro(source, 'orgtreePrevPerUserFunctions', true)
  const prevFns = prevFnsRaw ? rewriteForInertInstallFlow(prevFnsRaw) : ''
  const customUninstCheckRaw = extractMacro(source, 'customUnInstallCheckCurrentUser', true)
  const customUninstCheck = customUninstCheckRaw ? rewriteForInertInstallFlow(customUninstCheckRaw) : ''

  const isInner = opts.isInner !== false
  const isAdmin = opts.isAdmin !== false
  const outerSid = opts.outerSid || 'S-1-5-21-100-200-300-1001'
  const innerSid = opts.altAdmin ? 'S-1-5-21-100-200-300-500' : outerSid
  const closeExit = opts.closeExit ?? 0
  const uninstExit = opts.uninstExit ?? 0
  const uninstLaunchError = opts.uninstLaunchError === true
  const uninstLeavesExe = opts.uninstLeavesExe === true
  const logFails = opts.logFails === true
  const innerExpectedDir = opts.altAdmin ? adminPerUserDir : perUserDir
  const innerExpectedUninst = opts.altAdmin ? adminPerUserUninst : perUserUninst

  const nsi = `Unicode true
!include LogicLib.nsh
!include StrFunc.nsh
\${StrTrimNewLines}
Name "Orgtree install transition fixture"
OutFile "${path.join(dir, `${name}.exe`)}"
RequestExecutionLevel user
SilentInstall silent
!define PROJECT_DIR "${root}"
!define VERSION "4.11.2"
!define PRODUCT_NAME "Orgtree"
!define APP_EXECUTABLE_FILENAME "Orgtree.exe"
!define UNINSTALL_FILENAME "Uninstall Orgtree.exe"
!define SHORTCUT_NAME "Orgtree"
!define MENU_FILENAME "Orgtree"
!define INSTALL_REGISTRY_KEY "Software\\com.maurdekye.orgtree.fixture"
!define UNINSTALL_REGISTRY_KEY "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{fixture-scope}"

Var installMode
Var OrgLogPath
Var OrgLogStage
Var OrgLogDetail
Var OrgBootPending
Var OrgBootAction
Var BootOperatorSid
Var OrgUpgradeSelected
Var OrgPrevPerUserDir
Var OrgPrevPerUserExe
Var OrgPrevPerUserUninstall
Var OrgPrevPerUserAltAdmin
Var OrgInnerSid
Var FixtureShellCtx
Var FixtureActiveUser

!macro FixtureNote text
  Push $R9
  FileOpen $R9 "${traceFile}" a
  FileSeek $R9 0 END
  FileWrite $R9 "\${text}$\\r$\\n"
  FileClose $R9
  Pop $R9
!macroend

${orgLog}
Function orgtreeInstallerLog
  !insertmacro FixtureNote "LOG|$OrgLogStage|$OrgLogDetail"
  ${logFails ? 'SetErrors' : ''}
FunctionEnd

!macro _UAC_IsAdmin _a _b _t _f
  StrCmp "${isAdmin ? '1' : '0'}" "1" \`\${_t}\` \`\${_f}\`
!macroend
!define UAC_IsAdmin \`"" UAC_IsAdmin ""\`
!macro _UAC_IsInnerInstance _a _b _t _f
  StrCmp "${isInner ? '1' : '0'}" "1" \`\${_t}\` \`\${_f}\`
!macroend
!define UAC_IsInnerInstance \`"" UAC_IsInnerInstance ""\`
!define UAC_SYNCREGISTERS 0x1
!macro UAC_AsUser_Call type fn flags
  !insertmacro FixtureNote "AS_USER|\${fn}"
  Push $FixtureActiveUser
  StrCpy $FixtureActiveUser "outer"
  Call \${fn}
  Pop $FixtureActiveUser
!macroend

!macro IS_POWERSHELL_AVAILABLE
!macroend
!macro _CHECK_APP_RUNNING
!macroend
!macro BootHelpers
  !insertmacro FixtureNote "BOOT_HELPERS"
!macroend
!macro VcRuntimeRun
  !insertmacro FixtureNote "VC_RUNTIME"
!macroend
!macro VcRuntimeResult
!macroend

Function orgtreeCloseForUpgrade
  !insertmacro FixtureNote "UPGRADE_CLOSE"
  Push "1"
FunctionEnd

Function FixtureReadHkcu
  Exch $R8 ; val
  Exch 1
  Exch $R7 ; key
  Push $R6
  StrCpy $R6 ""
  \${if} $FixtureActiveUser == "outer"
    \${if} \${FileExists} "${outerHkcuMarker}"
      \${if} $R8 == "InstallLocation"
        StrCpy $R6 "${perUserDir}"
      \${elseif} $R8 == "UninstallString"
        StrCpy $R6 '"${perUserUninst}" /currentuser'
      \${endif}
    \${endif}
  \${else}
    \${if} \${FileExists} "${innerHkcuMarker}"
      \${if} $R8 == "InstallLocation"
        StrCpy $R6 "${innerExpectedDir}"
      \${elseif} $R8 == "UninstallString"
        StrCpy $R6 '"${innerExpectedUninst}" /currentuser'
      \${endif}
    \${endif}
  \${endif}
  Exch $R6
  Exch 2
  Pop $R8
  Pop $R7
FunctionEnd

Function FixtureDeleteShortcut
  Exch $R8 ; rel
  Exch 1
  Exch $R7 ; kind
  Push $R6
  \${if} $FixtureActiveUser == "outer"
    \${if} $R7 == "DESKTOP"
      StrCpy $R6 "${desktopUser}\\$R8"
    \${else}
      StrCpy $R6 "${smUser}\\$R8"
    \${endif}
  \${elseif} $FixtureShellCtx == "current"
    ${opts.altAdmin ? `
    \${if} $R7 == "DESKTOP"
      StrCpy $R6 "${desktopAdmin}\\$R8"
    \${else}
      StrCpy $R6 "${smAdmin}\\$R8"
    \${endif}
    ` : `
    \${if} $R7 == "DESKTOP"
      StrCpy $R6 "${desktopUser}\\$R8"
    \${else}
      StrCpy $R6 "${smUser}\\$R8"
    \${endif}
    `}
  \${else}
    \${if} $R7 == "DESKTOP"
      StrCpy $R6 "${desktopAll}\\$R8"
    \${else}
      StrCpy $R6 "${smAll}\\$R8"
    \${endif}
  \${endif}
  !insertmacro FixtureNote "DEL_SHORTCUT|$FixtureActiveUser|$FixtureShellCtx|$R7|$R8"
  Delete "$R6"
  Pop $R6
  Pop $R7
  Pop $R8
FunctionEnd

Function FixtureRmdirShortcut
  Exch $R8 ; rel
  Exch 1
  Exch $R7 ; kind
  \${if} $FixtureActiveUser == "outer"
    RMDir "${smUser}\\$R8"
  \${elseif} $FixtureShellCtx == "current"
    ${opts.altAdmin ? `RMDir "${smAdmin}\\$R8"` : `RMDir "${smUser}\\$R8"`}
  \${else}
    RMDir "${smAll}\\$R8"
  \${endif}
  Pop $R7
  Pop $R8
FunctionEnd

Function FixtureNsExec
  Exch $R7 ; cmd
  !insertmacro FixtureNote "NSEXEC|$FixtureActiveUser|$R7"
  Push $R6
  Push $R8
  StrCpy $R6 "$R7"
  ; Check SID probe
  Push $R6
  Push "WindowsIdentity"
  Call FixtureContains
  Pop $R8
  \${if} $R8 == "1"
    Pop $R8
    Pop $R6
    Pop $R7
    Push "${innerSid}"
    Push "0"
    Return
  \${endif}
  ; Check installer-upgrade.ps1
  Push $R6
  Push "installer-upgrade.ps1"
  Call FixtureContains
  Pop $R8
  \${if} $R8 == "1"
    Pop $R8
    Pop $R6
    Pop $R7
    Push "${closeExit === 0 ? 'closed gracefully' : 'synthetic close refused'}"
    Push "${closeExit}"
    Return
  \${endif}
  ; Check update-peruser-run-entry.ps1
  Push $R6
  Push "update-peruser-run-entry.ps1"
  Call FixtureContains
  Pop $R8
  \${if} $R8 == "1"
    Pop $R8
    Pop $R6
    Pop $R7
    Push "ok|rewritten=1;removed=0;startAtLogin=true"
    Push "0"
    Return
  \${endif}
  ; Check register-boot-engine.ps1
  Push $R6
  Push "register-boot-engine.ps1"
  Call FixtureContains
  Pop $R8
  \${if} $R8 == "1"
    Pop $R8
    Pop $R6
    Pop $R7
    Push "boot ok"
    Push "0"
    Return
  \${endif}
  Pop $R8
  Pop $R6
  Pop $R7
  Push "unknown"
  Push "0"
FunctionEnd

Function FixtureExecWait
  Exch $R7 ; cmd
  !insertmacro FixtureNote "EXECWAIT|$FixtureActiveUser|$R7"
  Push $R8
  Push $R7
  Push "${adminPerUserDir}"
  Call FixtureContains
  Pop $R8
  \${if} $R8 == "1"
    ; Command targeted the approving administrator's separate per-user install
    Pop $R8
    Pop $R7
    ClearErrors
    Delete "${adminPerUserExe}"
    Delete "${innerHkcuMarker}"
    Push "0"
    Return
  \${endif}
  Pop $R8
  Pop $R7
  ${uninstLaunchError ? `
  SetErrors
  Push "1"
  ` : `
  ClearErrors
  ${uninstExit === 0 && !uninstLeavesExe ? `
  Delete "${perUserExe}"
  Delete "${outerHkcuMarker}"
  ${opts.altAdmin ? '' : `Delete "${innerHkcuMarker}"`}
  ` : ''}
  Push "${uninstExit}"
  `}
FunctionEnd

Function FixtureContains
  Exch $R1 ; needle
  Exch 1
  Exch $R0 ; haystack
  Push $R2
  Push $R3
  Push $R4
  Push $R5
  StrLen $R2 $R1
  StrLen $R3 $R0
  StrCpy $R4 0
  loop:
    IntOp $R5 $R4 + $R2
    IntCmp $R5 $R3 check check notfound
  check:
    StrCpy $R5 $R0 $R2 $R4
    StrCmp $R5 $R1 found
    IntOp $R4 $R4 + 1
    Goto loop
  found:
    StrCpy $R0 "1"
    Goto done
  notfound:
    StrCpy $R0 "0"
  done:
  Pop $R5
  Pop $R4
  Pop $R3
  Pop $R2
  Exch $R0
  Exch 1
  Pop $R1
FunctionEnd

${restoreBoot}
${orgQuit}
${bootResult}
${removeLegacy}
${prevFns}
${prevFns ? '!insertmacro orgtreePrevPerUserFunctions' : ''}
${customCheckAppRunning}
${customUninstCheck}
${customInstall}

; Stock electron-builder include/installUtil.nsh:142-248 (inert).
; Declared AFTER customCheckAppRunning — matching real electron-builder order
; (build/installer.nsh -> installer.nsi:11 -> installer.nsi:91 installUtil.nsh).
Function uninstallOldVersion
  Exch $R1 ; rootKey
  ClearErrors
  Push 0
  Pop $R0
  \${if} $R1 == "SHELL_CONTEXT"
    !insertmacro FixtureNote "STOCK_UNINSTALL_SHELL|$FixtureActiveUser"
    Pop $R1
    Return
  \${endif}
  Push "${'Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{fixture-scope}'}"
  Push "UninstallString"
  Call FixtureReadHkcu
  Pop $R2
  \${if} $R2 == ""
    ClearErrors
    Pop $R1
    Return
  \${endif}
  Push "${'Software\\com.maurdekye.orgtree.fixture'}"
  Push "InstallLocation"
  Call FixtureReadHkcu
  Pop $R3
  !insertmacro FixtureNote "STOCK_UNINSTALL_HKCU|$FixtureActiveUser|$R3"
  Push '$R2 /S /KEEP_APP_DATA /currentuser --updated _?=$R3'
  Call FixtureExecWait
  Pop $R0
  Pop $R1
FunctionEnd

!macro uninstallOldVersion ROOT_KEY
  Push "\${ROOT_KEY}"
  Call uninstallOldVersion
!macroend

Function .onInit
  InitPluginsDir
  StrCpy $installMode "all"
  StrCpy $INSTDIR "${allUsersDir}"
  StrCpy $OrgUpgradeSelected "${opts.upgradeSelected ? '1' : '0'}"
  StrCpy $BootOperatorSid "${outerSid}"
  StrCpy $FixtureShellCtx "all"
  StrCpy $FixtureActiveUser "${isInner ? 'inner' : 'outer'}"
  ${perUserPresent ? `
  StrCpy $OrgPrevPerUserDir "${perUserDir}"
  StrCpy $OrgPrevPerUserExe "${perUserExe}"
  StrCpy $OrgPrevPerUserUninstall "${uninstallerPresent ? perUserUninst : ''}"
  ` : `
  StrCpy $OrgPrevPerUserDir ""
  StrCpy $OrgPrevPerUserExe ""
  StrCpy $OrgPrevPerUserUninstall ""
  `}
FunctionEnd

Function .onInstFailed
  Call orgtreeRestoreBootTasks
FunctionEnd

Function .onGUIEnd
  Call orgtreeRestoreBootTasks
FunctionEnd

${bootPreflight}

Section "install"
  !insertmacro FixtureNote "INSTALL_SECTION_START"
  ; Mirror installSection.nsh:35-37 (compile-time expansion of customCheckAppRunning)
  \${ifNot} \${UAC_IsInnerInstance}
    !insertmacro customCheckAppRunning
  \${endif}
  ; Mirror installSection.nsh:52-58 (SHELL_CONTEXT + HKEY_CURRENT_USER)
  !insertmacro uninstallOldVersion SHELL_CONTEXT
  \${if} $installMode == "all"
    !insertmacro uninstallOldVersion HKEY_CURRENT_USER
    ${customUninstCheck ? `
    !insertmacro customUnInstallCheckCurrentUser
    ` : `
    ; Stock installUtil.nsh:124-133 (ignores IfErrors and never checks surviving files)
    IfErrors stock_done 0
    \${if} $R0 != 0
      SetErrorLevel 2
      Quit
    \${endif}
    stock_done:
    `}
  \${endif}
  !insertmacro FixtureNote "INSTALL_APPLICATION_FILES"
  !insertmacro customInstall
SectionEnd
`

  const result = compileAndRun(dir, name, nsi)
  const trace = fs.existsSync(traceFile)
    ? fs.readFileSync(traceFile, 'utf8').split(/\r?\n/).filter(Boolean)
    : []
  return {
    status: result.status,
    trace,
    perUserDir,
    adminPerUserDir,
    allUsersDir,
    perUserExe,
    adminPerUserExe,
    files: {
      perUserExeExists: fs.existsSync(perUserExe),
      outerHkcuMarkerExists: fs.existsSync(outerHkcuMarker),
      adminPerUserExeExists: fs.existsSync(adminPerUserExe),
      innerHkcuMarkerExists: fs.existsSync(innerHkcuMarker),
      userDesktopLnkExists: fs.existsSync(userDesktopLnk),
      userSmLnkExists: fs.existsSync(userSmLnk),
      userLegacyLnkExists: fs.existsSync(userLegacyLnk),
      adminDesktopLnkExists: fs.existsSync(adminDesktopLnk),
      adminSmLnkExists: fs.existsSync(adminSmLnk),
      adminLegacyLnkExists: fs.existsSync(adminLegacyLnk),
      allDesktopLnkExists: fs.existsSync(allDesktopLnk),
      allSmLnkExists: fs.existsSync(allSmLnk),
    },
  }
}

test('2A: same-user split-token UAC closes per-user gracefully before Prepare/uninstall, removes shortcuts, updates HKCU Run', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const r = runInstallTransitionCase(t, 'same-user', { isInner: true, altAdmin: false })
  assert.equal(r.status, 0, `expected exit 0; trace:\n${r.trace.join('\n')}`)

  const closeIdx = r.trace.findIndex((l) => l.includes('NSEXEC|') && l.includes('installer-upgrade.ps1'))
  const prepareIdx = r.trace.findIndex((l) => l.includes('register-boot-engine.ps1') && l.includes('-Action Prepare'))
  const uninstIdx = r.trace.findIndex((l) => l.startsWith('STOCK_UNINSTALL_HKCU|'))
  const filesIdx = r.trace.indexOf('INSTALL_APPLICATION_FILES')
  const runIdx = r.trace.findIndex((l) => l.includes('update-peruser-run-entry.ps1'))

  assert.ok(closeIdx >= 0, `must invoke installer-upgrade.ps1 for per-user copy; trace:\n${r.trace.join('\n')}`)
  assert.ok(!r.trace[closeIdx].includes('-BootManaged'), 'per-user close must NOT pass -BootManaged')
  assert.ok(r.trace[closeIdx].includes(r.perUserDir), 'per-user close must target old per-user dir')
  assert.ok(prepareIdx > closeIdx, `graceful close (${closeIdx}) must precede Prepare (${prepareIdx})`)
  assert.ok(uninstIdx > prepareIdx, `Prepare (${prepareIdx}) must precede per-user uninstall (${uninstIdx})`)
  assert.ok(filesIdx > uninstIdx, `per-user uninstall (${uninstIdx}) must precede file copy (${filesIdx})`)
  assert.ok(runIdx > filesIdx, `update-peruser-run-entry.ps1 (${runIdx}) must run in customInstall after copy (${filesIdx})`)
  assert.ok(r.trace[runIdx].includes(r.perUserExe), 'Run helper must receive old per-user exe')
  assert.ok(r.trace[runIdx].includes(path.join(r.allUsersDir, 'Orgtree.exe')), 'Run helper must receive new all-users exe')

  assert.equal(r.files.perUserExeExists, false, 'old per-user exe must be removed')
  assert.equal(r.files.userDesktopLnkExists, false, 'leftover per-user desktop shortcut must be removed')
  assert.equal(r.files.userSmLnkExists, false, 'leftover per-user Start Menu shortcut must be removed')
  assert.equal(r.files.userLegacyLnkExists, false, 'legacy per-user Start Menu shortcut must be removed')
  assert.equal(r.files.allDesktopLnkExists, true, 'all-users desktop shortcut must remain untouched')
  assert.equal(r.files.allSmLnkExists, true, 'all-users Start Menu shortcut must remain untouched')
})

test('2B: graceful close failure + Cancel aborts BEFORE Prepare and BEFORE any uninstall or file change', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const r = runInstallTransitionCase(t, 'close-cancel', { isInner: true, altAdmin: false, closeExit: 1 })
  assert.equal(r.status, 2, `cancelled close must exit 2; trace:\n${r.trace.join('\n')}`)
  assert.ok(r.trace.some((l) => l.includes('installer-upgrade.ps1')), 'must attempt graceful close')
  assert.ok(r.trace.some((l) => l.startsWith('MSGBOX_RETRYCANCEL|')), 'must offer Retry/Cancel dialog')
  assert.ok(!r.trace.some((l) => l.includes('-Action Prepare')), 'Prepare must NOT run after close Cancel')
  assert.ok(!r.trace.some((l) => l.startsWith('STOCK_UNINSTALL_HKCU|')), 'uninstaller must NOT run after close Cancel')
  assert.ok(!r.trace.includes('INSTALL_APPLICATION_FILES'), 'no files may be copied after close Cancel')
  assert.equal(r.files.perUserExeExists, true, 'existing per-user install must remain untouched')
})

test('2C: missing per-user uninstaller stops cleanly BEFORE Prepare and BEFORE any file change', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const r = runInstallTransitionCase(t, 'missing-uninst', { isInner: true, altAdmin: false, uninstallerPresent: false })
  assert.equal(r.status, 2, `missing uninstaller must exit 2; trace:\n${r.trace.join('\n')}`)
  assert.ok(
    r.trace.some((l) => l.includes('LOG|prev-peruser-uninstaller-missing|')),
    `must log prev-peruser-uninstaller-missing; trace:\n${r.trace.join('\n')}`,
  )
  assert.ok(!r.trace.some((l) => l.includes('-Action Prepare')), 'Prepare must NOT run when uninstaller is missing')
  assert.ok(!r.trace.includes('INSTALL_APPLICATION_FILES'), 'no files may be installed when uninstaller is missing')
})

test('2D: alternate-admin UAC runs close, uninstaller, shortcuts, and HKCU Run under outer user token before file copy', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const r = runInstallTransitionCase(t, 'alt-admin-ok', { isInner: true, altAdmin: true })
  assert.equal(r.status, 0, `alternate-admin happy path must exit 0; trace:\n${r.trace.join('\n')}`)

  const closeIdx = r.trace.findIndex((l) => l.startsWith('NSEXEC|outer|') && l.includes('installer-upgrade.ps1'))
  const prepareIdx = r.trace.findIndex((l) => l.includes('register-boot-engine.ps1') && l.includes('-Action Prepare'))
  const uninstIdx = r.trace.findIndex((l) => l.startsWith('EXECWAIT|outer|') && l.includes('/currentuser'))
  const filesIdx = r.trace.indexOf('INSTALL_APPLICATION_FILES')
  const runIdx = r.trace.findIndex((l) => l.startsWith('NSEXEC|outer|') && l.includes('update-peruser-run-entry.ps1'))

  assert.ok(closeIdx >= 0, `alternate-admin close must run under outer user token; trace:\n${r.trace.join('\n')}`)
  assert.ok(!r.trace[closeIdx].includes('-BootManaged'), 'per-user close must NOT pass -BootManaged')
  assert.ok(prepareIdx > closeIdx, 'close must precede Prepare')
  assert.ok(uninstIdx > prepareIdx && uninstIdx < filesIdx, 'outer-user uninstaller must run after Prepare and before file copy')
  assert.ok(!r.trace[uninstIdx].includes('--keep-shortcuts'), 'per-user uninstaller must NOT keep per-user shortcuts')
  assert.ok(r.trace[uninstIdx].includes('/KEEP_APP_DATA'), 'per-user uninstaller must preserve user AppData')
  assert.ok(r.trace[uninstIdx].includes('--updated'), 'per-user uninstaller must pass --updated to keep AppData')
  assert.ok(runIdx > filesIdx, 'HKCU Run update must run under outer user token after install')
  assert.equal(r.files.perUserExeExists, false, 'original user per-user exe must be removed')
  assert.equal(r.files.userDesktopLnkExists, false, 'original user desktop shortcut must be removed')
  assert.equal(r.files.userSmLnkExists, false, 'original user Start Menu shortcut must be removed')
  assert.equal(r.files.allDesktopLnkExists, true, 'all-users desktop shortcut must stay intact')
})

test('2E: alternate-admin UAC uninstaller failure falls back to Option 2 — rolls back boot tasks and stops BEFORE file copy', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const r = runInstallTransitionCase(t, 'alt-admin-fail', { isInner: true, altAdmin: true, uninstExit: 1 })
  assert.equal(r.status, 2, `failed alternate-admin uninstall must exit 2; trace:\n${r.trace.join('\n')}`)
  assert.ok(
    r.trace.some((l) => l.includes('LOG|prev-peruser-uninstall-failed|')),
    `must log prev-peruser-uninstall-failed; trace:\n${r.trace.join('\n')}`,
  )
  assert.ok(
    r.trace.some((l) => l.includes('LOG|boot-rollback|')),
    `must roll back prepared boot tasks before stopping; trace:\n${r.trace.join('\n')}`,
  )
  assert.ok(!r.trace.includes('INSTALL_APPLICATION_FILES'), 'no all-users files may be written when original-user uninstall fails')
})

test('2F: same-user per-user uninstaller failure (launch error or surviving exe) rolls back and stops BEFORE file copy', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  for (const [label, extra] of [
    ['launch-err', { uninstLaunchError: true }],
    ['surviving-exe', { uninstExit: 0, uninstLeavesExe: true }],
  ]) {
    const r = runInstallTransitionCase(t, `same-fail-${label}`, { isInner: true, altAdmin: false, ...extra })
    assert.equal(r.status, 2, `${label}: must exit 2; trace:\n${r.trace.join('\n')}`)
    assert.ok(
      r.trace.some((l) => l.includes('LOG|prev-peruser-uninstall-failed|')),
      `${label}: must log prev-peruser-uninstall-failed; trace:\n${r.trace.join('\n')}`,
    )
    assert.ok(
      r.trace.some((l) => l.includes('LOG|boot-rollback|')),
      `${label}: must roll back prepared boot tasks; trace:\n${r.trace.join('\n')}`,
    )
    assert.ok(!r.trace.includes('INSTALL_APPLICATION_FILES'), `${label}: no all-users files may be written`)
  }
})

test('2G: already-elevated Setup (not UAC inner) switches per-user to all-users directly with close, shortcuts, and Run update', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const r = runInstallTransitionCase(t, 'already-elevated', { isInner: false, isAdmin: true, altAdmin: false })
  assert.equal(r.status, 0, `already-elevated switch must exit 0; trace:\n${r.trace.join('\n')}`)
  assert.ok(!r.trace.some((l) => l.startsWith('AS_USER|')), 'already-elevated Setup must not call UAC_AsUser_Call')
  assert.ok(r.trace.some((l) => l.includes('installer-upgrade.ps1')), 'must still gracefully close per-user copy')
  assert.ok(r.trace.some((l) => l.includes('update-peruser-run-entry.ps1')), 'must still update HKCU Run')
  assert.equal(r.files.userDesktopLnkExists, false, 'per-user desktop shortcut removed')
  assert.equal(r.files.userSmLnkExists, false, 'per-user Start Menu shortcut removed')
})

test('2H: negative control — fresh all-users install with no prior per-user copy skips per-user transition cleanly', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const r = runInstallTransitionCase(t, 'fresh-all-users', { isInner: true, altAdmin: false, perUserPresent: false })
  assert.equal(r.status, 0, `fresh all-users install must exit 0; trace:\n${r.trace.join('\n')}`)
  assert.ok(!r.trace.some((l) => l.includes('installer-upgrade.ps1')), 'fresh install must not run per-user close')
  assert.ok(!r.trace.some((l) => l.includes('update-peruser-run-entry.ps1')), 'fresh install must not touch HKCU Run')
  assert.ok(r.trace.includes('INSTALL_APPLICATION_FILES'))
  assert.equal(r.files.allDesktopLnkExists, true)
  assert.equal(r.files.allSmLnkExists, true)
})

test('2I: orgtreeCapturePrevPerUser parses quoted/unquoted UninstallString and derives missing InstallLocation', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const dir = makeTempFixture(t, 'orgtree-capture-prev-')
  const source = readNsh()
  const prevFns = rewriteForInertInstallFlow(extractMacro(source, 'orgtreePrevPerUserFunctions'))
  const outFile = path.join(dir, 'capture-out.txt')
  const nsi = `Unicode true
!include LogicLib.nsh
Name "Orgtree capture prev per-user fixture"
OutFile "${path.join(dir, 'capture.exe')}"
RequestExecutionLevel user
SilentInstall silent
!define APP_EXECUTABLE_FILENAME "Orgtree.exe"
!define SHORTCUT_NAME "Orgtree"
!define MENU_FILENAME "Orgtree"
!define INSTALL_REGISTRY_KEY "Software\\com.maurdekye.orgtree.fixture"
!define UNINSTALL_REGISTRY_KEY "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{fixture-scope}"
!define UAC_SYNCREGISTERS 0x1
!macro OrgLog stage detail
!macroend
!macro UAC_AsUser_Call type fn flags
  Call \${fn}
!macroend
Var OrgPrevPerUserDir
Var OrgPrevPerUserExe
Var OrgPrevPerUserUninstall
Var OrgPrevPerUserAltAdmin
Var FixtureShellCtx
Var FixtureCase
Var FixtureActiveUser

!macro FixtureNote text
!macroend
Function FixtureNsExec
  Pop $R9
  Push ""
  Push "0"
FunctionEnd
Function FixtureExecWait
  Pop $R9
  Push "0"
FunctionEnd
Function FixtureDeleteShortcut
  Pop $R9
  Pop $R9
FunctionEnd
Function FixtureRmdirShortcut
  Pop $R9
  Pop $R9
FunctionEnd
Function FixtureReadHkcu
  Exch $R8 ; val
  Exch 1
  Exch $R7 ; key
  Push $R6
  StrCpy $R6 ""
  \${if} $FixtureCase == "quoted"
    \${if} $R8 == "InstallLocation"
      StrCpy $R6 "${dir}\\user a\\Orgtree"
    \${elseif} $R8 == "UninstallString"
      StrCpy $R6 '"${dir}\\user a\\Orgtree\\Uninstall Orgtree.exe" /currentuser'
    \${endif}
  \${elseif} $FixtureCase == "unquoted"
    \${if} $R8 == "InstallLocation"
      StrCpy $R6 "${dir}\\user b\\Orgtree"
    \${elseif} $R8 == "UninstallString"
      StrCpy $R6 "${dir}\\user b\\Orgtree\\Uninstall Orgtree.exe /currentuser"
    \${endif}
  \${elseif} $FixtureCase == "uninst-only"
    \${if} $R8 == "UninstallString"
      StrCpy $R6 '"${dir}\\user c\\Orgtree\\Uninstall Orgtree.exe" /currentuser'
    \${endif}
  \${elseif} $FixtureCase == "dir-only"
    \${if} $R8 == "InstallLocation"
      StrCpy $R6 "${dir}\\user d\\Orgtree"
    \${endif}
  \${endif}
  Exch $R6
  Exch 2
  Pop $R8
  Pop $R7
FunctionEnd

${prevFns}
!insertmacro orgtreePrevPerUserFunctions

Section
  FileOpen $R9 "${outFile}" w
  StrCpy $FixtureCase "quoted"
  Call orgtreeCapturePrevPerUser
  FileWrite $R9 "quoted|$OrgPrevPerUserDir|$OrgPrevPerUserExe|$OrgPrevPerUserUninstall$\\r$\\n"
  StrCpy $FixtureCase "unquoted"
  Call orgtreeCapturePrevPerUser
  FileWrite $R9 "unquoted|$OrgPrevPerUserDir|$OrgPrevPerUserExe|$OrgPrevPerUserUninstall$\\r$\\n"
  StrCpy $FixtureCase "uninst-only"
  Call orgtreeCapturePrevPerUser
  FileWrite $R9 "uninst-only|$OrgPrevPerUserDir|$OrgPrevPerUserExe|$OrgPrevPerUserUninstall$\\r$\\n"
  StrCpy $FixtureCase "dir-only"
  Call orgtreeCapturePrevPerUser
  FileWrite $R9 "dir-only|$OrgPrevPerUserDir|$OrgPrevPerUserExe|$OrgPrevPerUserUninstall$\\r$\\n"
  StrCpy $FixtureCase "none"
  Call orgtreeCapturePrevPerUser
  FileWrite $R9 "none|$OrgPrevPerUserDir|$OrgPrevPerUserExe|$OrgPrevPerUserUninstall$\\r$\\n"
  FileClose $R9
SectionEnd
`
  const ran = compileAndRun(dir, 'capture', nsi)
  assert.equal(ran.status, 0)
  const rows = Object.fromEntries(
    fs.readFileSync(outFile, 'utf8')
      .trim()
      .split(/\r?\n/)
      .map((line) => {
        const [k, d, e, u] = line.split('|')
        return [k, { dir: d, exe: e, uninst: u }]
      }),
  )
  assert.equal(rows.quoted.dir.toLowerCase(), path.join(dir, 'user a', 'Orgtree').toLowerCase())
  assert.equal(rows.quoted.exe.toLowerCase(), path.join(dir, 'user a', 'Orgtree', 'Orgtree.exe').toLowerCase())
  assert.equal(rows.quoted.uninst.toLowerCase(), path.join(dir, 'user a', 'Orgtree', 'Uninstall Orgtree.exe').toLowerCase())

  assert.equal(rows.unquoted.uninst.toLowerCase(), path.join(dir, 'user b', 'Orgtree', 'Uninstall Orgtree.exe').toLowerCase())

  assert.equal(rows['uninst-only'].dir.toLowerCase(), path.join(dir, 'user c', 'Orgtree').toLowerCase())
  assert.equal(rows['uninst-only'].exe.toLowerCase(), path.join(dir, 'user c', 'Orgtree', 'Orgtree.exe').toLowerCase())
  assert.equal(rows['uninst-only'].uninst.toLowerCase(), path.join(dir, 'user c', 'Orgtree', 'Uninstall Orgtree.exe').toLowerCase())

  assert.equal(rows['dir-only'].dir.toLowerCase(), path.join(dir, 'user d', 'Orgtree').toLowerCase())
  assert.equal(rows['dir-only'].uninst, '')

  assert.deepEqual(rows.none, { dir: '', exe: '', uninst: '' })
})

test('2J: alternate-admin UAC with BOTH accounts populated removes original user copy and preserves approving admin copy', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const r = runInstallTransitionCase(t, 'alt-admin-both', {
    isInner: true,
    altAdmin: true,
    perUserPresent: true,
    adminPerUserPresent: true,
  })
  assert.equal(r.status, 0, `dual-account alternate-admin switch must exit 0; trace:\n${r.trace.join('\n')}`)

  const closeIdx = r.trace.findIndex((l) => l.startsWith('NSEXEC|outer|') && l.includes('installer-upgrade.ps1'))
  const prepareIdx = r.trace.findIndex((l) => l.includes('register-boot-engine.ps1') && l.includes('-Action Prepare'))
  const outerUninstIdx = r.trace.findIndex((l) => l.startsWith('EXECWAIT|outer|') && l.includes(r.perUserDir))
  const shellUninstIdx = r.trace.findIndex((l) => l === 'STOCK_UNINSTALL_SHELL|inner')
  const filesIdx = r.trace.indexOf('INSTALL_APPLICATION_FILES')
  const runIdx = r.trace.findIndex((l) => l.startsWith('NSEXEC|outer|') && l.includes('update-peruser-run-entry.ps1'))

  assert.ok(closeIdx >= 0, `original user's per-user copy must be closed under outer token; trace:\n${r.trace.join('\n')}`)
  assert.ok(prepareIdx > closeIdx, 'close must precede Prepare')
  assert.ok(outerUninstIdx > prepareIdx && outerUninstIdx < filesIdx, 'original user uninstall must run after Prepare and before file copy')
  assert.ok(shellUninstIdx > outerUninstIdx && shellUninstIdx < filesIdx, 'SHELL_CONTEXT (HKLM) uninstall must still run normally')
  assert.ok(runIdx > filesIdx, 'original user HKCU Run update must run under outer token after copy')

  assert.ok(
    !r.trace.some((l) => l.startsWith('STOCK_UNINSTALL_HKCU|')),
    `stock uninstallOldVersion HKEY_CURRENT_USER must NOT run against approving admin hive; trace:\n${r.trace.join('\n')}`,
  )
  assert.ok(
    !r.trace.some((l) => l.startsWith('EXECWAIT|') && l.includes(r.adminPerUserDir)),
    `approving admin's uninstaller must NEVER execute; trace:\n${r.trace.join('\n')}`,
  )
  assert.ok(
    r.trace.some((l) => l.includes('LOG|prev-peruser-skip-admin-hkcu|')),
    `must log prev-peruser-skip-admin-hkcu when skipping stock HKCU uninstall; trace:\n${r.trace.join('\n')}`,
  )

  // Original user's per-user copy and shortcuts are removed
  assert.equal(r.files.perUserExeExists, false, 'original user per-user exe must be removed')
  assert.equal(r.files.outerHkcuMarkerExists, false, 'original user HKCU registration must be removed')
  assert.equal(r.files.userDesktopLnkExists, false, 'original user desktop shortcut must be removed')
  assert.equal(r.files.userSmLnkExists, false, 'original user Start Menu shortcut must be removed')
  assert.equal(r.files.userLegacyLnkExists, false, 'original user legacy Start Menu shortcut must be removed')

  // Approving administrator's separate per-user copy and shortcuts are untouched
  assert.equal(r.files.adminPerUserExeExists, true, 'approving admin separate per-user exe must remain untouched')
  assert.equal(r.files.innerHkcuMarkerExists, true, 'approving admin HKCU registration must remain untouched')
  assert.equal(r.files.adminDesktopLnkExists, true, 'approving admin desktop shortcut must remain untouched')
  assert.equal(r.files.adminSmLnkExists, true, 'approving admin Start Menu shortcut must remain untouched')
  assert.equal(r.files.adminLegacyLnkExists, true, 'approving admin legacy Start Menu shortcut must remain untouched')

  // All-users shortcuts remain intact
  assert.equal(r.files.allDesktopLnkExists, true, 'all-users desktop shortcut must remain intact')
  assert.equal(r.files.allSmLnkExists, true, 'all-users Start Menu shortcut must remain intact')
})

test('2K: alternate-admin UAC with no original-user install still preserves approving admin separate per-user copy', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const r = runInstallTransitionCase(t, 'alt-admin-only', {
    isInner: true,
    altAdmin: true,
    perUserPresent: false,
    adminPerUserPresent: true,
  })
  assert.equal(r.status, 0, `alternate-admin fresh/upgrade install must exit 0; trace:\n${r.trace.join('\n')}`)
  assert.ok(!r.trace.some((l) => l.includes('installer-upgrade.ps1')), 'must not close nonexistent original-user copy')
  assert.ok(!r.trace.some((l) => l.includes('update-peruser-run-entry.ps1')), 'must not touch Run when original user had no per-user copy')
  assert.ok(r.trace.includes('STOCK_UNINSTALL_SHELL|inner'), 'SHELL_CONTEXT (HKLM) uninstall must still run normally')
  assert.ok(
    !r.trace.some((l) => l.startsWith('STOCK_UNINSTALL_HKCU|')),
    `stock uninstallOldVersion HKEY_CURRENT_USER must NOT remove approving admin copy; trace:\n${r.trace.join('\n')}`,
  )
  assert.ok(r.trace.includes('INSTALL_APPLICATION_FILES'))
  assert.equal(r.files.adminPerUserExeExists, true, 'approving admin per-user exe must remain untouched')
  assert.equal(r.files.innerHkcuMarkerExists, true, 'approving admin HKCU registration must remain untouched')
  assert.equal(r.files.adminDesktopLnkExists, true, 'approving admin desktop shortcut must remain untouched')
  assert.equal(r.files.adminSmLnkExists, true, 'approving admin Start Menu shortcut must remain untouched')
  assert.equal(r.files.adminLegacyLnkExists, true, 'approving admin legacy Start Menu shortcut must remain untouched')
})

test('2L: alternate-admin dual-account skip clears stale OrgLog errors before customUnInstallCheckCurrentUser', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  const r = runInstallTransitionCase(t, 'alt-admin-log-err', {
    isInner: true,
    altAdmin: true,
    perUserPresent: true,
    adminPerUserPresent: true,
    logFails: true,
  })
  assert.equal(r.status, 0, `unwritable installer log during skip must not trigger false uninstall-failed abort; trace:\n${r.trace.join('\n')}`)
  assert.ok(r.trace.includes('INSTALL_APPLICATION_FILES'))
  assert.equal(r.files.perUserExeExists, false, 'original user copy must be removed')
  assert.equal(r.files.adminPerUserExeExists, true, 'approving admin copy must remain untouched')
})

// ---------------------------------------------------------------------------
// GROUP 3: Isolated PowerShell 5.1 tests for tools/update-peruser-run-entry.ps1
// (in-memory registry table — ZERO live registry reads or writes)
// ---------------------------------------------------------------------------
test('3A: update-peruser-run-entry.ps1 rewrites when startAtLogin=true, removes when false, defaults true, and ignores unrelated entries', {
  skip: process.platform !== 'win32' ? 'Windows only' : false,
}, (t) => {
  assert.ok(fs.existsSync(runHelperPath), `helper missing: ${runHelperPath}`)
  const dir = makeTempFixture(t, 'orgtree-run-helper-')
  const oldExe = 'C:\\Users\\Test User\\AppData\\Local\\Programs\\Orgtree\\Orgtree.exe'
  const newExe = 'C:\\Program Files\\Orgtree\\Orgtree.exe'

  const settingsTrue = path.join(dir, 'settings-true.json')
  const settingsFalse = path.join(dir, 'settings-false.json')
  const settingsMissing = path.join(dir, 'settings-missing.json')
  fs.writeFileSync(settingsTrue, JSON.stringify({ startAtLogin: true }), 'utf8')
  fs.writeFileSync(settingsFalse, JSON.stringify({ startAtLogin: false }), 'utf8')

  const psScript = `
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. '${runHelperPath.replaceAll("'", "''")}'

function Run-Case([hashtable]$Initial, [string]$SettingsPath) {
  $script:store = @{}
  foreach ($k in $Initial.Keys) { $script:store[$k] = $Initial[$k] }
  function Get-PerUserRunValues {
    $copy = @{}
    foreach ($k in $script:store.Keys) { $copy[$k] = $script:store[$k] }
    return $copy
  }
  function Set-PerUserRunValue([string]$Name, [string]$Value) {
    $script:store[$Name] = $Value
  }
  function Remove-PerUserRunValue([string]$Name) {
    $script:store.Remove($Name)
  }
  $summary = Invoke-PerUserRunUpdate -OldExecutablePath '${oldExe}' -NewExecutablePath '${newExe}' -SettingsPath $SettingsPath
  return [pscustomobject]@{ summary = $summary; store = $script:store }
}

$base = @{
  'electron.app.Orgtree' = '"${oldExe}" --background'
  'OrgtreeUnquoted' = '${oldExe.toLowerCase()} --background'
  'OneDrive' = '"C:\\Users\\Test User\\AppData\\Local\\Microsoft\\OneDrive\\OneDrive.exe" /background'
  'OtherUserOrgtree' = '"C:\\Users\\Other\\AppData\\Local\\Programs\\Orgtree\\Orgtree.exe" --background'
  'NonPathEntry' = 'not::a::valid\\path?*<>'
  'NumericEntry' = 42
}

$rTrue = Run-Case $base '${settingsTrue.replaceAll("'", "''")}'
$rFalse = Run-Case $base '${settingsFalse.replaceAll("'", "''")}'
$rDefault = Run-Case @{ 'electron.app.Orgtree' = '"${oldExe}" --background' } '${settingsMissing.replaceAll("'", "''")}'
$rNone = Run-Case @{ 'OneDrive' = '"C:\\OneDrive.exe" /bg' } '${settingsTrue.replaceAll("'", "''")}'

[pscustomobject]@{
  rTrue = $rTrue
  rFalse = $rFalse
  rDefault = $rDefault
  rNone = $rNone
} | ConvertTo-Json -Depth 5 -Compress
`
  const ran = spawnSync(ps51, ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-Command', psScript], {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 30000,
  })
  assert.equal(ran.status, 0, `PowerShell 5.1 run failed:\n${ran.stdout}\n${ran.stderr}`)
  const out = JSON.parse(ran.stdout.trim())

  // startAtLogin = true: rewrites both quoted and unquoted old-exe entries, preserves unrelated
  assert.equal(out.rTrue.summary, 'ok|rewritten=2;removed=0;startAtLogin=true')
  assert.equal(out.rTrue.store['electron.app.Orgtree'], `"${newExe}" --background`)
  assert.equal(out.rTrue.store['OrgtreeUnquoted'], `"${newExe}" --background`)
  assert.equal(out.rTrue.store['OneDrive'], '"C:\\Users\\Test User\\AppData\\Local\\Microsoft\\OneDrive\\OneDrive.exe" /background')
  assert.equal(out.rTrue.store['OtherUserOrgtree'], '"C:\\Users\\Other\\AppData\\Local\\Programs\\Orgtree\\Orgtree.exe" --background')
  assert.equal(out.rTrue.store['NonPathEntry'], 'not::a::valid\\path?*<>')
  assert.equal(out.rTrue.store['NumericEntry'], 42)

  // startAtLogin = false: removes matching entries, preserves unrelated
  assert.equal(out.rFalse.summary, 'ok|rewritten=0;removed=2;startAtLogin=false')
  assert.equal('electron.app.Orgtree' in out.rFalse.store, false)
  assert.equal('OrgtreeUnquoted' in out.rFalse.store, false)
  assert.equal(out.rFalse.store['OneDrive'], '"C:\\Users\\Test User\\AppData\\Local\\Microsoft\\OneDrive\\OneDrive.exe" /background')
  assert.equal(out.rFalse.store['OtherUserOrgtree'], '"C:\\Users\\Other\\AppData\\Local\\Programs\\Orgtree\\Orgtree.exe" --background')

  // missing desktop-settings.json: defaults startAtLogin = true
  assert.equal(out.rDefault.summary, 'ok|rewritten=1;removed=0;startAtLogin=true')
  assert.equal(out.rDefault.store['electron.app.Orgtree'], `"${newExe}" --background`)

  // no matching entry: no-op, never creates an entry
  assert.equal(out.rNone.summary, 'ok|rewritten=0;removed=0;startAtLogin=true')
  assert.deepEqual(Object.keys(out.rNone.store), ['OneDrive'])
})

test('3B: update-peruser-run-entry.ps1 avoids Windows PowerShell 5.1 hazards', () => {
  assert.ok(fs.existsSync(runHelperPath), `helper missing: ${runHelperPath}`)
  const code = fs
    .readFileSync(runHelperPath, 'utf8')
    .split(/\r?\n/)
    .filter((l) => !/^\s*#/.test(l))
    .join('\n')
  assert.doesNotMatch(code, /New-Object\s+(['"])?System\.Collections\.Generic\./i)
  assert.doesNotMatch(code, /\$matches\b/)
  assert.doesNotMatch(code, /\[string\]::Equals\(/i)
  assert.doesNotMatch(code, /\[IO\.Path\]::Combine\(/i)
})

// ---------------------------------------------------------------------------
// GROUP 4: Documentation check
// ---------------------------------------------------------------------------
test('4: docs/windows-release.md documents switching a per-user installation to all-users', () => {
  const docs = fs.readFileSync(docsPath, 'utf8')
  assert.match(docs, /Switching a per-user installation to all users/i)
  assert.match(docs, /UAC_IsInnerInstance|elevated inner instance/i)
  assert.match(docs, /HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run/i)
  assert.match(docs, /alternate-admin|separate administrator/i)
})
