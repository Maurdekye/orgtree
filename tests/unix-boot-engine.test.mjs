// The background engine on macOS and Linux (docket
// mac-and-linux-background-engine-that-starts-auto): the LaunchAgent, the
// systemd user unit and the XDG autostart entry the installed app writes
// (apps/desktop/main/unixboot.ts), the commands that load them, and the
// POSIX trust check the desktop applies to the host's attach descriptor
// (policy.ts judgePosixTrust).
//
// WHAT THIS FILE CAN AND CANNOT PROVE. Anywhere: the generated files, their
// quoting, the exact launchctl/systemctl sequence (a fake runner), the trust
// rules. On a Mac with plutil, the plist lints; on Linux with
// systemd-analyze / desktop-file-validate, the unit and entry verify. That
// launchd or systemd really starts the host and it answers on its port is
// tools/ci/boot-engine-smoke.mjs, run on the CI runners.
import test from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import vm from 'node:vm'
import { build, transformSync } from 'esbuild'
import { createRequire } from 'node:module'

const dir = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'orgtree-unixboot-')))
test.after(() => fs.rmSync(dir, { recursive: true, force: true }))
const load = async (source, name) => {
  const out = path.join(dir, `${name}.cjs`)
  await build({ entryPoints: [source], outfile: out, bundle: true, platform: 'node', format: 'cjs', logLevel: 'error' })
  return createRequire(import.meta.url)(out)
}
const boot = await load('apps/desktop/main/unixboot.ts', 'unixboot')
const policy = await load('apps/desktop/main/policy.ts', 'policy')
const streamerAutoMod = await load('apps/desktop/main/streamer-auto.ts', 'streamer-auto')
const linkType = process.platform === 'win32' ? 'junction' : 'dir'

const mac = { platform: 'darwin', home: '/Users/alex', appId: 'com.maurdekye.orgtree',
  engine: '/Applications/Orgtree.app/Contents/Resources/engine/orgtree-engine', dataRoot: '/Users/alex/Library/Application Support/Orgtree v2/data' }
const deb = { platform: 'linux', home: '/home/alex', appId: 'com.maurdekye.orgtree',
  engine: '/opt/Orgtree/resources/engine/orgtree-engine', dataRoot: '/home/alex/.config/Orgtree v2/data' }
const appImage = { ...deb, engine: '/tmp/.mount_OrgtrXYZ/resources/engine/orgtree-engine', appImage: '/home/alex/Apps/Orgtree 4.1.0.AppImage' }

const has = cmd => { try { execFileSync('sh', ['-c', `command -v ${cmd}`], { stdio: 'ignore' }); return true } catch { return false } }

test('the command: the installed engine binary in host mode, with the data folder and a usual PATH', () => {
  const c = boot.bootCommand(deb)
  assert.equal(c.program, deb.engine)
  assert.deepEqual(c.args, ['host'])
  assert.equal(c.env.ORGTREE_V2_DATA, deb.dataRoot)
  assert.equal(c.env.PATH, '/home/alex/.local/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin')
  assert.match(boot.bootCommand(mac).env.PATH, /^\/Users\/alex\/\.local\/bin:\/opt\/homebrew\/bin:/)
  assert.equal(c.env.ELECTRON_RUN_AS_NODE, undefined)
})

test('an AppImage registers the AppImage file itself (its mount is temporary) and runs the host through it as node', () => {
  const c = boot.bootCommand(appImage)
  assert.equal(c.program, appImage.appImage)
  assert.deepEqual(c.args, ['-e', boot.APPIMAGE_HOST_JS])
  assert.equal(c.env.ELECTRON_RUN_AS_NODE, '1')
  assert.doesNotMatch(boot.APPIMAGE_HOST_JS, /[$%`"]/, 'the wrapper survives every quoting unchanged')
  assert.doesNotMatch(boot.systemdUnit(appImage), /\.mount_/, 'nothing names the temporary mount')
})

test('the AppImage wrapper starts resources/engine/orgtree-engine host beside its own executable and passes its exit code on', { skip: process.platform === 'win32' && 'the engine stand-in is a POSIX script' }, () => {
  const fake = fs.mkdtempSync(path.join(dir, 'appimage-'))
  const engineDir = path.join(fake, 'resources', 'engine')
  fs.mkdirSync(engineDir, { recursive: true })
  // node stands in for the AppImage's electron binary; a script for the engine
  const node = path.join(fake, path.basename(process.execPath))
  fs.copyFileSync(process.execPath, node)
  const engine = path.join(engineDir, 'orgtree-engine')
  fs.writeFileSync(engine, '#!/bin/sh\n[ "$1" = host ] && exit 7\nexit 1\n', { mode: 0o755 })
  let code = 0
  try { execFileSync(node, ['-e', boot.APPIMAGE_HOST_JS], { stdio: 'ignore' }) } catch (e) { code = e.status }
  assert.equal(code, 7)
})

test('macOS: the LaunchAgent runs at load, restarts only after a failure, no sooner than a minute, and skips a removed app', () => {
  const plist = boot.launchAgentPlist(mac)
  assert.equal(boot.bootFile(mac, 'launchd'), '/Users/alex/Library/LaunchAgents/com.maurdekye.orgtree.engine.plist')
  assert.match(plist, /<key>Label<\/key><string>com\.maurdekye\.orgtree\.engine<\/string>/)
  assert.match(plist, /<key>RunAtLoad<\/key><true\/>/)
  assert.match(plist, /<key>KeepAlive<\/key>\s*<dict><key>SuccessfulExit<\/key><false\/><\/dict>/)
  assert.match(plist, /<key>ThrottleInterval<\/key><integer>60<\/integer>/)
  assert.match(plist, /<key>ProcessType<\/key><string>Standard<\/string>/, 'normal priority, as the Windows task')
  const args = [...plist.matchAll(/^ {4}<string>(.*)<\/string>$/gm)].map(m => m[1])
  assert.deepEqual(args, ['/bin/sh', '-c', 'test -x &quot;$0&quot; || exit 0; exec &quot;$0&quot; &quot;$@&quot;', mac.engine, 'host'])
  assert.match(plist, /<key>ORGTREE_V2_DATA<\/key><string>\/Users\/alex\/Library\/Application Support\/Orgtree v2\/data<\/string>/)
  assert.match(boot.launchAgentPlist({ ...mac, dataRoot: '/x/a&b<c>' }), /<string>\/x\/a&amp;b&lt;c&gt;<\/string>/)
})

test('macOS: the plist lints (plutil, on a Mac)', { skip: !has('plutil') && 'no plutil here' }, () => {
  const file = path.join(dir, 'agent.plist')
  fs.writeFileSync(file, boot.launchAgentPlist(mac))
  execFileSync('plutil', ['-lint', file])
})

test('the launchd guard: a present engine is exec\'d with its arguments, a missing one exits 0', { skip: process.platform === 'win32' && 'no /bin/sh' }, () => {
  const guard = 'test -x "$0" || exit 0; exec "$0" "$@"'
  assert.equal(execFileSync('/bin/sh', ['-c', guard, '/bin/echo', 'host']).toString(), 'host\n')
  assert.equal(execFileSync('/bin/sh', ['-c', guard, '/nonexistent/orgtree-engine', 'host']).toString(), '')
})

test('Linux: the systemd user unit, quoted, restarting on failure like the task (a minute apart, three times)', () => {
  const unit = boot.systemdUnit(deb)
  assert.equal(boot.bootFile(deb, 'systemd'), '/home/alex/.config/systemd/user/orgtree-engine.service')
  assert.match(unit, /^ConditionPathExists=\/opt\/Orgtree\/resources\/engine\/orgtree-engine$/m)
  assert.match(unit, /^ExecStart="\/opt\/Orgtree\/resources\/engine\/orgtree-engine" "host"$/m)
  assert.match(unit, /^Environment="ORGTREE_V2_DATA=\/home\/alex\/\.config\/Orgtree v2\/data"$/m)
  assert.match(unit, /^Restart=on-failure$/m)
  assert.match(unit, /^RestartSec=60$/m)
  assert.match(unit, /^StartLimitBurst=4$/m)
  assert.match(unit, /^KillMode=mixed$/m)
  assert.match(unit, /^UMask=0077$/m, 'the engine creates private folders whatever the user manager umask')
  assert.match(unit, /^WantedBy=default\.target$/m)
  assert.doesNotMatch(unit, /Nice=|CPUSchedulingPriority=/, 'normal priority')
  assert.equal(boot.systemdQuote('a "b" \\ 100% $HOME'), '"a \\"b\\" \\\\ 100%% $$HOME"')
})

test('Linux: the unit verifies (systemd-analyze, where present)', { skip: !has('systemd-analyze') && 'no systemd-analyze here' }, () => {
  const d = fs.mkdtempSync(path.join(dir, 'unit-'))
  const engine = path.join(d, 'orgtree-engine')
  fs.writeFileSync(engine, '#!/bin/sh\n', { mode: 0o755 })
  const file = path.join(d, 'orgtree-engine.service')
  fs.writeFileSync(file, boot.systemdUnit({ ...deb, engine, home: d }))
  execFileSync('systemd-analyze', ['--user', 'verify', file], { stdio: 'pipe' })
})

test('Linux without systemd --user: an XDG autostart entry with the same command', () => {
  const entry = boot.autostartEntry(appImage)
  assert.equal(boot.bootFile(deb, 'autostart'), '/home/alex/.config/autostart/orgtree-engine.desktop')
  assert.match(entry, /^TryExec=\/home\/alex\/Apps\/Orgtree 4\.1\.0\.AppImage$/m)
  assert.match(entry, /^Exec=env "ORGTREE_V2_DATA=\/home\/alex\/\.config\/Orgtree v2\/data" PATH=\/home\/alex\/\.local\/bin:\/usr\/local\/bin:\/usr\/bin:\/bin:\/usr\/sbin:\/sbin ELECTRON_RUN_AS_NODE=1 "\/home\/alex\/Apps\/Orgtree 4\.1\.0\.AppImage" -e "/m)
  assert.match(entry, /^NoDisplay=true$/m)
  assert.equal(boot.desktopExecQuote('a$b`c"d\\e 50%'), '"a\\$b\\`c\\"d\\\\e 50%%"')
})

test('Linux: the autostart entry validates (desktop-file-validate, where present)', { skip: !has('desktop-file-validate') && 'no desktop-file-validate here' }, () => {
  const file = path.join(dir, 'orgtree-engine.desktop')
  fs.writeFileSync(file, boot.autostartEntry(deb))
  execFileSync('desktop-file-validate', [file], { stdio: 'pipe' })
})

/** Fake I/O: records commands, answers from a table keyed by the command line. */
function fakeIo(answers = {}, files = {}) {
  const calls = [], detached = []
  const io = {
    runner: async (file, args) => { const key = [file, ...args].join(' '); calls.push(key); return answers[key] ?? { code: 0, stdout: '', stderr: '' } },
    read: f => files[f] ?? null,
    write: (f, t) => { files[f] = t; calls.push(`write ${f}`) },
    remove: f => { delete files[f]; calls.push(`remove ${f}`) },
    uid: () => 501,
    detach: c => { detached.push(c) },
  }
  return { io, calls, files, detached }
}

test('macOS registering: write, bootstrap and kickstart when new; an unchanged, loaded agent is only kickstarted', async () => {
  const label = 'gui/501/com.maurdekye.orgtree.engine'
  const file = boot.bootFile(mac, 'launchd')
  const fresh = fakeIo({ [`launchctl print ${label}`]: { code: 113, stdout: '', stderr: 'not found' } })
  const r = await boot.ensureBootEngine(mac, fresh.io)
  assert.deepEqual(r, { manager: 'launchd', file, changed: true, started: true })
  assert.deepEqual(fresh.calls, [`launchctl bootout ${label}`, `write ${file}`, `launchctl print ${label}`,
    `launchctl bootstrap gui/501 ${file}`, `launchctl kickstart ${label}`])
  const again = fakeIo({}, { ...fresh.files })
  assert.equal((await boot.ensureBootEngine(mac, again.io)).changed, false)
  assert.deepEqual(again.calls, [`launchctl print ${label}`, `launchctl kickstart ${label}`], 'a running engine is never restarted')
  const moved = fakeIo({}, { ...fresh.files })
  await boot.ensureBootEngine({ ...mac, engine: '/Users/alex/Desktop/Orgtree.app/Contents/Resources/engine/orgtree-engine' }, moved.io)
  assert.equal(moved.calls[0], `launchctl bootout ${label}`, 'a moved app replaces the loaded agent')
  const refused = fakeIo({ [`launchctl print ${label}`]: { code: 113, stdout: '', stderr: '' }, [`launchctl bootstrap gui/501 ${file}`]: { code: 5, stdout: '', stderr: 'Input/output error' } })
  assert.deepEqual(await boot.ensureBootEngine(mac, refused.io), { manager: 'launchd', file, changed: true, started: false, error: 'launchctl bootstrap: Input/output error' })
})

test('Linux registering: systemd enables and starts the unit (restart only when it changed); the autostart entry is removed', async () => {
  const file = boot.bootFile(deb, 'systemd')
  const s = fakeIo({}, { [boot.bootFile(deb, 'autostart')]: 'old' })
  assert.deepEqual(await boot.ensureBootEngine(deb, s.io), { manager: 'systemd', file, changed: true, started: true })
  assert.deepEqual(s.calls, ['systemctl --user show-environment', `write ${file}`, 'systemctl --user daemon-reload',
    'systemctl --user enable orgtree-engine.service', 'systemctl --user restart orgtree-engine.service', `remove ${boot.bootFile(deb, 'autostart')}`])
  const again = fakeIo({}, { ...s.files })
  await boot.ensureBootEngine(deb, again.io)
  assert.ok(again.calls.includes('systemctl --user start orgtree-engine.service') && !again.calls.some(c => c.includes('restart')))
})

test('Linux without systemd --user: the autostart entry is written and this session\'s host is started now', async () => {
  const a = fakeIo({ 'systemctl --user show-environment': { code: 1, stdout: '', stderr: 'Failed to connect to bus' } })
  const r = await boot.ensureBootEngine(appImage, a.io)
  assert.equal(r.manager, 'autostart')
  assert.equal(r.started, true)
  assert.equal(r.systemdSkipped, 'systemctl --user show-environment: Failed to connect to bus')
  assert.equal(a.files[boot.bootFile(deb, 'autostart')], boot.autostartEntry(appImage))
  assert.deepEqual(a.detached, [boot.bootCommand(appImage)])
})

// "Run on startup" (docket start-at-login-off-means-nothing-of-orgtree-star):
// the switch changes what starts at the NEXT login and touches nothing that
// runs now. Turning it on mid-session must not start a second engine (the
// session already has one); turning it off must not stop the one serving it.
test('run on startup on: registered for the next login, nothing started now', async () => {
  const label = 'gui/501/com.maurdekye.orgtree.engine'
  const m = fakeIo()
  assert.deepEqual(await boot.enableBootEngine(mac, m.io), { manager: 'launchd', file: boot.bootFile(mac, 'launchd'), changed: true, started: false })
  assert.deepEqual(m.calls, [`write ${boot.bootFile(mac, 'launchd')}`], 'macOS: only the agent file is written; launchd loads it at login')
  assert.equal(m.files[boot.bootFile(mac, 'launchd')], boot.launchAgentPlist(mac))
  assert.ok(!m.calls.some(c => c.includes(label)), 'no launchctl call: nothing loaded, kicked or booted out now')
  const s = fakeIo({}, { [boot.bootFile(deb, 'autostart')]: 'old' })
  assert.equal((await boot.enableBootEngine(deb, s.io)).started, false)
  assert.deepEqual(s.calls, ['systemctl --user show-environment', `write ${boot.bootFile(deb, 'systemd')}`, 'systemctl --user daemon-reload',
    'systemctl --user enable orgtree-engine.service', `remove ${boot.bootFile(deb, 'autostart')}`], 'systemd: enabled, never started or restarted')
  const a = fakeIo({ 'systemctl --user show-environment': { code: 1, stdout: '', stderr: 'Failed to connect to bus' } })
  const r = await boot.enableBootEngine(deb, a.io)
  assert.equal(r.manager, 'autostart')
  assert.equal(a.files[boot.bootFile(deb, 'autostart')], boot.autostartEntry(deb))
  assert.deepEqual(a.detached, [], 'the autostart path starts no host now')
})

test('run on startup off: nothing starts at the next login, and a running host is left running', async () => {
  const m = fakeIo({}, { [boot.bootFile(mac, 'launchd')]: 'x' })
  await boot.disableBootEngine(mac, m.io)
  assert.deepEqual(m.calls, [`remove ${boot.bootFile(mac, 'launchd')}`], 'macOS: the agent file goes; no bootout (that would stop the host)')
  const l = fakeIo({}, { [boot.bootFile(deb, 'autostart')]: 'x' })
  await boot.disableBootEngine(deb, l.io)
  assert.deepEqual(l.calls, ['systemctl --user disable orgtree-engine.service', `remove ${boot.bootFile(deb, 'autostart')}`])
  assert.ok(!l.calls.some(c => c.includes('--now') || c.includes(' stop ')), 'Linux: disabled without --now; the running unit keeps running')
})

test('removing undoes every registration', async () => {
  const m = fakeIo({}, { [boot.bootFile(mac, 'launchd')]: 'x' })
  await boot.removeBootEngine(mac, m.io)
  assert.deepEqual(m.calls, ['launchctl bootout gui/501/com.maurdekye.orgtree.engine', `remove ${boot.bootFile(mac, 'launchd')}`])
  const l = fakeIo()
  await boot.removeBootEngine(deb, l.io)
  assert.deepEqual(l.calls, ['systemctl --user disable --now orgtree-engine.service', `remove ${boot.bootFile(deb, 'systemd')}`,
    'systemctl --user daemon-reload', `remove ${boot.bootFile(deb, 'autostart')}`])
})

test('POSIX descriptor trust: this user\'s 0600 file in this user\'s folders; anything another user could write or read is refused', () => {
  const st = (uid, mode, kind = 'dir') => ({ uid, mode, isFile: () => kind === 'file', isDirectory: () => kind === 'dir' })
  const file = st(501, 0o100600, 'file')
  const dirs = [['/home/alex/.config/Orgtree v2/data', st(501, 0o40755)], ['/home/alex', st(501, 0o40750)], ['/home', st(0, 0o40755)], ['/', st(0, 0o40755)]]
  assert.equal(policy.judgePosixTrust(501, file, dirs).ok, true)
  assert.match(policy.judgePosixTrust(501, st(502, 0o100600, 'file'), dirs).detail, /owner 502 is not current user 501/)
  assert.match(policy.judgePosixTrust(501, st(501, 0o100644, 'file'), dirs).detail, /mode 644/)
  assert.match(policy.judgePosixTrust(501, st(501, 0o120777, 'link'), dirs).detail, /not a regular file/)
  assert.match(policy.judgePosixTrust(501, file, [['/d', st(501, 0o40775)], ...dirs.slice(1)]).detail, /directory writable by others/)
  assert.match(policy.judgePosixTrust(501, file, [dirs[0], ['/home/alex', st(502, 0o40755)], ...dirs.slice(2)]).detail, /ancestor \/home\/alex \(owner 502\)/)
  assert.match(policy.judgePosixTrust(501, file, [dirs[0], ['/shared', st(0, 0o40777)], dirs[3]]).detail, /ancestor \/shared/)
  assert.equal(policy.judgePosixTrust(501, file, [dirs[0], ['/tmp', st(0, 0o41777)], dirs[3]]).ok, true, 'a sticky ancestor (/tmp) cannot have our folder replaced')
})

test('the login shell PATH comes first, then the fixed list, each folder once, relative entries dropped', () => {
  assert.equal(boot.bootPath('/home/alex', 'linux', '/home/alex/.nvm/versions/node/v22/bin:/usr/bin:relative::/home/alex/.local/bin'),
    '/home/alex/.nvm/versions/node/v22/bin:/usr/bin:/home/alex/.local/bin:/usr/local/bin:/bin:/usr/sbin:/sbin')
  assert.match(boot.systemdUnit({ ...deb, shellPath: '/home/alex/.volta/bin' }), /^Environment="PATH=\/home\/alex\/\.volta\/bin:\/home\/alex\/\.local\/bin:/m)
  assert.equal(boot.parseShellPath('motd noise\n__ORGTREE_LOGIN_PATH__/a:/b__ORGTREE_LOGIN_PATH__trailing'), '/a:/b')
  assert.equal(boot.parseShellPath('no markers here'), '')
})

test('the login shell PATH is read from the profile with a clean environment (not the caller\'s PATH)', { skip: process.platform === 'win32' && 'no POSIX login shell' }, async () => {
  const home = fs.mkdtempSync(path.join(dir, 'home-'))
  fs.writeFileSync(path.join(home, '.profile'), 'echo profile noise\nexport PATH="/opt/fakecli/bin:$PATH"\n')
  const before = process.env.PATH
  process.env.PATH = '/caller/only/bin:' + before
  try {
    const p = await boot.loginShellPath('/bin/sh', home)
    assert.match(p, /^\/opt\/fakecli\/bin:/)
    assert.doesNotMatch(p, /\/caller\/only\/bin/, 'the desktop\'s own PATH never leaks in: Terminal and Dock launches agree')
  } finally { process.env.PATH = before }
  assert.equal(await boot.loginShellPath('/nonexistent/shell', home, 1000), '', 'no shell: the fixed list alone')
})

test('a login bash skips ~/.bashrc unless its profile sources it: the login and the interactive reads are merged', { skip: !has('bash') || process.platform === 'win32' ? 'no bash login shell here' : false }, async () => {
  const home = fs.mkdtempSync(path.join(dir, 'home-'))
  fs.writeFileSync(path.join(home, '.bash_profile'), 'export PATH="/opt/from-profile/bin:$PATH"\n')
  fs.writeFileSync(path.join(home, '.bashrc'), 'export PATH="/opt/from-rc/bin:$PATH"\n')
  const p = await boot.loginShellPath('/bin/bash', home)
  assert.match(p, /\/opt\/from-rc\/bin/)
  assert.match(p, /\/opt\/from-profile\/bin/)
})

test('a session without a D-Bus bus (DBUS_SESSION_BUS_ADDRESS=disabled:) still reaches systemd --user', async () => {
  const s = fakeIo()
  s.io.env = { DBUS_SESSION_BUS_ADDRESS: 'disabled:', XDG_RUNTIME_DIR: '/run/user/1001' }
  const r = await boot.ensureBootEngine(appImage, s.io)
  assert.equal(r.manager, 'systemd')
  assert.ok(s.calls.length > 0 && s.calls.filter(c => c.includes('systemctl')).every(c => c.startsWith('env -u DBUS_SESSION_BUS_ADDRESS systemctl --user ')), s.calls.join('\n'))
  assert.deepEqual(boot.childEnv({ DBUS_SESSION_BUS_ADDRESS: 'disabled:', HOME: '/h' }), { HOME: '/h' })
  const real = { DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1001/bus', HOME: '/h' }
  assert.equal(boot.childEnv(real), real)
  const normal = fakeIo()
  normal.io.env = real
  await boot.ensureBootEngine(appImage, normal.io)
  assert.ok(normal.calls.includes('systemctl --user show-environment'))
})

test('the data folder is created private, and an install made group-writable is tightened up to Orgtree own folder', () => {
  const app = '/home/alex/.config/Orgtree v2', data = app + '/data'
  const modes = { '/home/alex/.config': 0o40775, [app]: 0o40775, [data]: 0o40775 }
  const owners = { '/home/alex/.config': 1000, [app]: 1000, [data]: 1000 }
  const made = [], chmods = []
  const io = { mkdir: d => made.push(d), stat: d => ({ uid: owners[d], mode: modes[d] }), chmod: (d, m) => { chmods.push([d, m]); modes[d] = 0o40000 | m }, uid: () => 1000 }
  assert.deepEqual(boot.privateDataFolders(data, app, io), { tightened: [data, app] })
  assert.deepEqual(made, [data])
  assert.deepEqual(chmods, [[data, 0o700], [app, 0o700]], '~/.config is not Orgtree own folder and is never changed')
  // the policy now accepts a descriptor there
  const file = { uid: 1000, mode: 0o100600, isFile: () => true, isDirectory: () => false }
  const dir = m => ({ uid: 1000, mode: m, isFile: () => false, isDirectory: () => true })
  assert.equal(policy.judgePosixTrust(1000, file, [[data, dir(modes[data])], [app, dir(modes[app])], ['/home/alex/.config', dir(0o40755)]]).ok, true)
  // already private, or not this user's: untouched
  modes[data] = 0o40700; modes[app] = 0o40700; owners[app] = 0
  chmods.length = 0
  assert.deepEqual(boot.privateDataFolders(data, app, io), { tightened: [] })
  assert.deepEqual(chmods, [])
  // a custom root outside Orgtree's folder: only the root itself
  const custom = '/srv/orgtree-data'
  modes[custom] = 0o40770; owners[custom] = 1000
  assert.deepEqual(boot.privateDataFolders(custom, app, io), { tightened: [custom] })
  // never throws
  assert.match(boot.privateDataFolders(data, app, { ...io, mkdir: () => { throw new Error('EACCES') } }).error, /EACCES/)
})

test('real folders under a 0002 umask end up 0700', { skip: process.platform === 'win32' && 'POSIX modes' }, () => {
  const old = process.umask(0o002)
  try {
    const app = fs.mkdtempSync(path.join(os.tmpdir(), 'orgtree-private-'))
    fs.chmodSync(app, 0o775)
    const data = path.join(app, 'data')
    const r = boot.privateDataFolders(data, app)
    assert.deepEqual(r, { tightened: [app] }, 'the new data folder is created 0700; only the existing 0775 parent needs tightening')
    assert.equal(fs.statSync(data).mode & 0o777, 0o700)
    assert.equal(fs.statSync(app).mode & 0o777, 0o700)
  } finally { process.umask(old) }
})

// Guarding the fixed systemd unit / autostart entry / macOS LaunchAgent against
// a second data folder or profile (@item:orgtree/linux-a-second-orgtree-data-folder-hijacks-the-f):
// executes the real `bootAttached` closure from apps/desktop/main/index.ts with
// real files in a temporary HOME and a fake systemctl/launchctl runner (never
// invoking a real service manager).
const mainSource = fs.readFileSync('apps/desktop/main/index.ts', 'utf8').replace(/\r\n/g, '\n')
function sliceMain(from, to) {
  const start = mainSource.indexOf(from)
  const end = mainSource.indexOf(to, start + from.length)
  assert.ok(start >= 0 && end > start, `apps/desktop/main/index.ts must contain ${from.trim()} ... ${to.trim()}`)
  return mainSource.slice(start, end)
}

function bootAttachedSnippet() {
  const early = sliceMain('    app.on(\'will-quit\', () => preferences.flushSync())\n', '    // Streamer mode while a streaming app')
  const postEarly = sliceMain('    app.on(\'will-quit\', () => streamerAuto.stop())\n', '    loginPreference()')
  const dataRootSetup = sliceMain('      const defaultDataFolder = ', '      // An AppImage running WITHOUT a FUSE mount')
  const missingGate = sliceMain('      while (\n        isCustomRoot(engineOptions.dataRoot)', '        const { response }')
    .replace(/^[\s\S]*?while\s*\(/, '')
    .replace(/\)\s*\{\s*$/, '')
  const bootFn = sliceMain('      const bootAttached = async () => {', "      if (process.platform === 'win32' && engineOptions.binary) {")
  const combined = [
    'let unixStartupDisabled = false;',
    'const appHandlers = [];',
    early.replace("app.on('will-quit', () => preferences.flushSync())", ''),
    postEarly.replace("app.on('will-quit', () => streamerAuto.stop())", ''),
    dataRootSetup,
    bootFn,
    'this.runBootAttached = bootAttached;',
    'this.offersMissingRecovery = () => (' + missingGate + ');',
    'this.runStartupFlow = async () => { if (this.offersMissingRecovery()) return { recovery: true, attached: false }; return { recovery: false, attached: await bootAttached() }; };',
    'this.getUnixBootInputs = () => unixBootInputs;',
    'this.getEngineDataRoot = () => engineOptions.dataRoot;',
    'this.getCustomDataRoot = () => engineOptions.customDataRoot;',
    'this.getFromEnv = () => isDataRootFromEnv();',
    'this.getUnixStartupDisabled = () => unixStartupDisabled;',
  ].join('\n')
  return transformSync(combined, { loader: 'ts', target: 'node22' }).code
}

function makeTempHomeBootHarness({
  platform,
  packaged = true,
  version = '4.6.9',
  appId = 'com.maurdekye.orgtree',
  startAtLogin = true,
  env = {},
  dataRoot,
  activeProfile = null,
  seedFiles = {},
  createDefaultDataDir = false,
  savedDataLocation = null,
}) {
  const homeNative = fs.realpathSync.native(fs.mkdtempSync(path.join(dir, `home-${platform}-`)))
  const home = homeNative.replace(/\\/g, '/')
  const userData = platform === 'darwin'
    ? path.posix.join(home, 'Library', 'Application Support', 'Orgtree v2')
    : path.posix.join(home, '.config', 'Orgtree v2')
  const effectiveUserData = activeProfile ?? userData
  const defaultDataFolder = path.posix.join(userData, 'data')
  if (createDefaultDataDir) fs.mkdirSync(defaultDataFolder, { recursive: true })
  if (savedDataLocation) {
    fs.mkdirSync(userData, { recursive: true })
    fs.writeFileSync(
      path.join(userData, 'data-location.json'),
      JSON.stringify({ version: 1, dataRoot: savedDataLocation, previousRoot: defaultDataFolder }, null, 2),
      'utf8',
    )
  }
  const resolvedEnv = typeof env === 'function' ? env({ home, userData, defaultDataFolder }) : env
  const engineBinary = platform === 'darwin'
    ? '/Applications/Orgtree.app/Contents/Resources/engine/orgtree-engine'
    : '/opt/Orgtree/resources/engine/orgtree-engine'

  for (const [rel, content] of Object.entries(seedFiles)) {
    const full = path.posix.join(home, rel)
    fs.mkdirSync(path.dirname(full), { recursive: true })
    fs.writeFileSync(full, content, 'utf8')
  }

  const calls = []
  const detached = []
  const infoLogs = []
  const warnLogs = []
  const createdDirs = []
  const io = {
    runner: async (file, args) => {
      const cmd = [file, ...args].join(' ')
      calls.push(cmd)
      if (file === 'launchctl' && args[0] === 'print') return { code: 113, stdout: '', stderr: 'not found' }
      return { code: 0, stdout: '', stderr: '' }
    },
    read: f => { try { return fs.readFileSync(f, 'utf8') } catch { return null } },
    write: (f, text) => {
      fs.mkdirSync(path.dirname(f), { recursive: true })
      fs.writeFileSync(f, text, 'utf8')
      calls.push(`write ${f}`)
    },
    remove: f => {
      fs.rmSync(f, { force: true })
      calls.push(`remove ${f}`)
    },
    uid: () => 501,
    env: resolvedEnv,
    detach: c => { detached.push(c) },
  }

  const folderIo = {
    mkdir: d => { createdDirs.push(d); fs.mkdirSync(d, { recursive: true }) },
    stat: () => ({ uid: 501, mode: 0o40700 }),
    chmod: () => {},
    uid: () => 501,
  }

  const ctx = {
    fs: {
      ...fs,
      existsSync: p => p === engineBinary ? true : fs.existsSync(p),
    },
    path,
    os: { homedir: () => home },
    app: {
      isPackaged: packaged,
      getVersion: () => version,
      getAppPath: () => home,
      getPath: name => {
        if (name === 'userData') return effectiveUserData
        throw new Error(`unexpected app.getPath(${name})`)
      },
    },
    process: { platform, env: resolvedEnv, resourcesPath: home },
    identity: { appId, ownDataRootOnly: false },
    RELEASE_APP_ID: 'com.maurdekye.orgtree',
    defaultUserData: userData,
    directory: path.join(home, 'engine'),
    rustEngine: engineBinary,
    postgresLaunchOptions: () => ({}),
    resolveDataRoot: (req, ud, id) => {
      const r = policy.resolveDataRoot(req, ud, id)
      return typeof dataRoot === 'function' ? dataRoot({ home, userData, defaultDataFolder, resolved: r }) : (dataRoot ?? r)
    },
    isDataRootFromEnv: policy.isDataRootFromEnv,
    readDataLocationConfig: policy.readDataLocationConfig,
    canonicalPath: policy.canonicalPath,
    rebuildTray: () => {},
    runtimeCopyFailed: false,
    extractedAppDir: null,
    unixBootInputs: null,
    unixShellPath: async () => '',
    preferences: { get: () => ({ startAtLogin }) },
    resolveUnixStartupOwnership: boot.resolveUnixStartupOwnership,
    registersBootEngine: boot.registersBootEngine,
    isNonDefaultDataRoot: boot.isNonDefaultDataRoot,
    privateDataFolders: (d, u) => boot.privateDataFolders(d, u, folderIo),
    bootInputsFor: boot.bootInputsFor,
    disableBootEngine: inputs => boot.disableBootEngine(inputs, io),
    ensureBootEngine: inputs => boot.ensureBootEngine(inputs, io),
    engine: {
      attach: async () => true,
      attachWithRetry: async () => true,
    },
    console: {
      info: (...a) => infoLogs.push(a.join(' ')),
      warn: (...a) => warnLogs.push(a.join(' ')),
    },
  }
  vm.runInNewContext(bootAttachedSnippet(), ctx)
  return { home, userData, defaultDataFolder, engineBinary, calls, detached, infoLogs, warnLogs, createdDirs, ctx }
}

test('Linux stable build with non-default ORGTREE_V2_DATA or ORGTREE_V2_PROFILE leaves pre-seeded unit and autostart byte-unchanged with zero systemctl calls (startAtLogin true and false)', async () => {
  const sentinelUnit = '[Unit]\nDescription=Real Org Existing Unit\n# sentinel-linux-unit-bytes\n'
  const sentinelAutostart = '[Desktop Entry]\nName=Real Org Existing Autostart\n# sentinel-linux-autostart-bytes\n'
  for (const mode of ['ORGTREE_V2_DATA', 'ORGTREE_V2_PROFILE']) {
    for (const startAtLogin of [true, false]) {
      const secondDir = fs.mkdtempSync(path.join(dir, `second-linux-${mode}-${startAtLogin}-`)).replace(/\\/g, '/')
      const h = makeTempHomeBootHarness({
        platform: 'linux',
        startAtLogin,
        env: mode === 'ORGTREE_V2_DATA' ? { ORGTREE_V2_DATA: secondDir } : { ORGTREE_V2_PROFILE: secondDir },
        dataRoot: mode === 'ORGTREE_V2_DATA' ? secondDir : undefined,
        seedFiles: {
          '.config/systemd/user/orgtree-engine.service': sentinelUnit,
          '.config/autostart/orgtree-engine.desktop': sentinelAutostart,
        },
      })
      const attached = await h.ctx.runBootAttached()
      assert.equal(attached, false, `${mode} startAtLogin=${startAtLogin}: must skip boot registration`)
      assert.equal(h.ctx.getUnixBootInputs(), null, `${mode} startAtLogin=${startAtLogin}: unixBootInputs must remain null`)
      assert.equal(fs.readFileSync(path.posix.join(h.home, '.config/systemd/user/orgtree-engine.service'), 'utf8'), sentinelUnit,
        `${mode} startAtLogin=${startAtLogin}: pre-seeded systemd unit must be byte-unchanged`)
      assert.equal(fs.readFileSync(path.posix.join(h.home, '.config/autostart/orgtree-engine.desktop'), 'utf8'), sentinelAutostart,
        `${mode} startAtLogin=${startAtLogin}: pre-seeded autostart entry must be byte-unchanged`)
      assert.deepEqual(h.calls, [], `${mode} startAtLogin=${startAtLogin}: zero systemctl or file calls`)
      assert.deepEqual(h.detached, [], `${mode} startAtLogin=${startAtLogin}: zero detached launches`)
      assert.equal(h.infoLogs.length, 1, `${mode} startAtLogin=${startAtLogin}: logs one info line naming the reason`)
      assert.match(h.infoLogs[0], /non-default data/i)
    }
  }
})

test('macOS stable build with non-default ORGTREE_V2_DATA or ORGTREE_V2_PROFILE leaves pre-seeded LaunchAgent byte-unchanged with zero launchctl calls (startAtLogin true and false)', async () => {
  const sentinelPlist = '<?xml version="1.0" encoding="UTF-8"?>\n<!-- sentinel-macos-launchagent-bytes -->\n'
  for (const mode of ['ORGTREE_V2_DATA', 'ORGTREE_V2_PROFILE']) {
    for (const startAtLogin of [true, false]) {
      const secondDir = fs.mkdtempSync(path.join(dir, `second-mac-${mode}-${startAtLogin}-`)).replace(/\\/g, '/')
      const h = makeTempHomeBootHarness({
        platform: 'darwin',
        startAtLogin,
        env: mode === 'ORGTREE_V2_DATA' ? { ORGTREE_V2_DATA: secondDir } : { ORGTREE_V2_PROFILE: secondDir },
        dataRoot: mode === 'ORGTREE_V2_DATA' ? secondDir : undefined,
        seedFiles: {
          'Library/LaunchAgents/com.maurdekye.orgtree.engine.plist': sentinelPlist,
        },
      })
      const attached = await h.ctx.runBootAttached()
      assert.equal(attached, false, `${mode} startAtLogin=${startAtLogin}: must skip macOS boot registration`)
      assert.equal(h.ctx.getUnixBootInputs(), null, `${mode} startAtLogin=${startAtLogin}: unixBootInputs must remain null`)
      assert.equal(fs.readFileSync(path.posix.join(h.home, 'Library/LaunchAgents/com.maurdekye.orgtree.engine.plist'), 'utf8'), sentinelPlist,
        `${mode} startAtLogin=${startAtLogin}: pre-seeded LaunchAgent must be byte-unchanged`)
      assert.deepEqual(h.calls, [], `${mode} startAtLogin=${startAtLogin}: zero launchctl or file calls`)
      assert.equal(h.infoLogs.length, 1, `${mode} startAtLogin=${startAtLogin}: logs one info line naming the reason`)
      assert.match(h.infoLogs[0], /non-default data/i)
    }
  }
})

test('default root and env set to the exact default root still register and start the unit on Linux and macOS', async () => {
  // Linux default root (env unset)
  const linDefault = makeTempHomeBootHarness({ platform: 'linux', startAtLogin: true, env: {} })
  assert.equal(await linDefault.ctx.runBootAttached(), true)
  const expectedUnit = boot.systemdUnit({
    platform: 'linux', home: linDefault.home, appId: 'com.maurdekye.orgtree',
    engine: linDefault.engineBinary, dataRoot: path.join(linDefault.userData, 'data'), shellPath: '',
  })
  const linUnitPath = path.posix.join(linDefault.home, '.config/systemd/user/orgtree-engine.service')
  assert.equal(fs.readFileSync(linUnitPath, 'utf8'), expectedUnit, 'default Linux unit is byte-identical')
  assert.deepEqual(linDefault.calls, [
    'systemctl --user show-environment',
    `write ${linUnitPath}`,
    'systemctl --user daemon-reload',
    'systemctl --user enable orgtree-engine.service',
    'systemctl --user restart orgtree-engine.service',
    `remove ${path.posix.join(linDefault.home, '.config/autostart/orgtree-engine.desktop')}`,
  ])
  assert.deepEqual(linDefault.infoLogs, [])

  // Linux ORGTREE_V2_DATA explicitly set to default root (with trailing slash)
  const hSame = makeTempHomeBootHarness({
    platform: 'linux',
    startAtLogin: true,
    createDefaultDataDir: true,
    env: ({ defaultDataFolder }) => ({ ORGTREE_V2_DATA: `${defaultDataFolder}/` }),
  })
  assert.equal(await hSame.ctx.runBootAttached(), true, 'ORGTREE_V2_DATA equal to default root still registers on Linux')
  assert.ok(hSame.calls.includes('systemctl --user enable orgtree-engine.service'))
  assert.ok(hSame.calls.includes('systemctl --user restart orgtree-engine.service'))
  assert.deepEqual(hSame.infoLogs, [])

  // macOS default root (env unset) and env equal to default root
  const macDefault = makeTempHomeBootHarness({ platform: 'darwin', startAtLogin: true, env: {} })
  assert.equal(await macDefault.ctx.runBootAttached(), true)
  const expectedPlist = boot.launchAgentPlist({
    platform: 'darwin', home: macDefault.home, appId: 'com.maurdekye.orgtree',
    engine: macDefault.engineBinary, dataRoot: path.join(macDefault.userData, 'data'), shellPath: '',
  })
  const macPlistPath = path.posix.join(macDefault.home, 'Library/LaunchAgents/com.maurdekye.orgtree.engine.plist')
  assert.equal(fs.readFileSync(macPlistPath, 'utf8'), expectedPlist, 'default macOS plist is byte-identical')
  assert.ok(macDefault.calls.includes(`launchctl bootstrap gui/501 ${macPlistPath}`))
  assert.deepEqual(macDefault.infoLogs, [])

  const macSame = makeTempHomeBootHarness({
    platform: 'darwin',
    startAtLogin: true,
    createDefaultDataDir: true,
    env: ({ defaultDataFolder }) => ({ ORGTREE_V2_DATA: `${defaultDataFolder}/` }),
  })
  assert.equal(await macSame.ctx.runBootAttached(), true, 'ORGTREE_V2_DATA equal to default root still registers on macOS')
  assert.ok(macSame.calls.some(c => c.startsWith('launchctl bootstrap gui/501 ')))
  assert.deepEqual(macSame.infoLogs, [])
})

test('saved Data location move: explicit current folder registers, explicit old pre-move folder skips (no write, restart or disable) on Linux and macOS', async () => {
  const sentinelLinux = '[Unit]\nDescription=Moved Primary Org\n# keep-moved-linux\n'
  const sentinelMac = '<?xml version="1.0" encoding="UTF-8"?>\n<!-- keep-moved-mac -->\n'
  for (const platform of ['linux', 'darwin']) {
    const movedRoot = fs.realpathSync.native(fs.mkdtempSync(path.join(dir, `moved-primary-${platform}-`)))
    // 1. Explicitly opening the moved-to current folder registers as normal
    const hCurrent = makeTempHomeBootHarness({
      platform,
      startAtLogin: true,
      createDefaultDataDir: true,
      savedDataLocation: movedRoot,
      env: { ORGTREE_V2_DATA: movedRoot },
    })
    assert.equal(await hCurrent.ctx.runBootAttached(), true, `${platform}: explicit current moved folder must register`)
    assert.equal(hCurrent.ctx.getUnixStartupDisabled(), false, `${platform}: switch stays enabled for explicit current moved folder`)
    assert.equal(hCurrent.ctx.getUnixBootInputs()?.dataRoot, movedRoot, `${platform}: host receives canonical moved root`)
    assert.equal(hCurrent.ctx.getEngineDataRoot(), movedRoot, `${platform}: engine receives exact same canonical moved root`)
    assert.deepEqual(hCurrent.infoLogs, [])

    // 2. Explicitly opening the old pre-move factory folder skips (no write, no restart, no disable)
    for (const startAtLogin of [true, false]) {
      const seedFiles = platform === 'linux'
        ? { '.config/systemd/user/orgtree-engine.service': sentinelLinux }
        : { 'Library/LaunchAgents/com.maurdekye.orgtree.engine.plist': sentinelMac }
      const hOld = makeTempHomeBootHarness({
        platform,
        startAtLogin,
        createDefaultDataDir: true,
        savedDataLocation: movedRoot,
        env: ({ defaultDataFolder }) => ({ ORGTREE_V2_DATA: defaultDataFolder }),
        seedFiles,
      })
      assert.equal(await hOld.ctx.runBootAttached(), false, `${platform} startAtLogin=${startAtLogin}: old pre-move folder must skip`)
      assert.equal(hOld.ctx.getUnixStartupDisabled(), true, `${platform} startAtLogin=${startAtLogin}: switch disabled for old pre-move folder`)
      assert.equal(hOld.ctx.getUnixBootInputs(), null)
      assert.deepEqual(hOld.calls, [], `${platform} startAtLogin=${startAtLogin}: zero service calls or file edits`)
      const file = platform === 'linux'
        ? path.posix.join(hOld.home, '.config/systemd/user/orgtree-engine.service')
        : path.posix.join(hOld.home, 'Library/LaunchAgents/com.maurdekye.orgtree.engine.plist')
      assert.equal(fs.readFileSync(file, 'utf8'), platform === 'linux' ? sentinelLinux : sentinelMac)
      assert.equal(hOld.infoLogs.length, 1)
      assert.match(hOld.infoLogs[0], /non-default data/i)
    }
  }
})

test('path canonicalisation in bootAttached: symlinked intermediate, missing intermediate and missing dir fail closed with info log; verified alias passes canonical path to both host and engine', async () => {
  const sentinelUnit = '[Unit]\nDescription=Keep Untouched Canon\n'
  for (const platform of ['linux', 'darwin']) {
    const otherBase = fs.realpathSync.native(fs.mkdtempSync(path.join(dir, `canon-other-${platform}-`)))
    const otherSub = path.join(otherBase, 'sub')
    const otherData = path.join(otherBase, 'data')
    fs.mkdirSync(otherSub, { recursive: true })
    fs.mkdirSync(otherData, { recursive: true })

    // 1. Symlinked intermediate + `..` resolving to another dir
    const hSymlink = makeTempHomeBootHarness({
      platform,
      startAtLogin: true,
      createDefaultDataDir: true,
      seedFiles: platform === 'linux'
        ? { '.config/systemd/user/orgtree-engine.service': sentinelUnit }
        : { 'Library/LaunchAgents/com.maurdekye.orgtree.engine.plist': sentinelUnit },
      env: ({ userData }) => {
        const sneaky = path.join(userData, 'sneaky')
        fs.symlinkSync(otherSub, sneaky, linkType)
        const raw = `${sneaky}${path.sep}..${path.sep}data`
        assert.ok(raw.includes('..'))
        return { ORGTREE_V2_DATA: raw }
      },
    })
    assert.equal(await hSymlink.ctx.runBootAttached(), false, `${platform}: symlinked intermediate to other dir must skip`)
    assert.deepEqual(hSymlink.calls, [])
    assert.equal(hSymlink.infoLogs.length, 1)
    assert.match(hSymlink.infoLogs[0], /non-default data/i)

    // 2. Missing intermediate + `..` and missing directory fail closed with info log
    for (const kind of ['missing-intermediate', 'missing-dir']) {
      const hMissing = makeTempHomeBootHarness({
        platform,
        startAtLogin: true,
        createDefaultDataDir: true,
        seedFiles: platform === 'linux'
          ? { '.config/systemd/user/orgtree-engine.service': sentinelUnit }
          : { 'Library/LaunchAgents/com.maurdekye.orgtree.engine.plist': sentinelUnit },
        env: ({ home, userData }) => ({
          ORGTREE_V2_DATA: kind === 'missing-intermediate'
            ? `${userData}${path.sep}missing-mid${path.sep}..${path.sep}data`
            : path.join(home, 'no-such-dir'),
        }),
      })
      assert.equal(await hMissing.ctx.runBootAttached(), false, `${platform} ${kind}: must fail closed`)
      assert.deepEqual(hMissing.calls, [], `${platform} ${kind}: zero service calls`)
      assert.equal(hMissing.infoLogs.length, 1, `${platform} ${kind}: logs info line`)
      assert.match(hMissing.infoLogs[0], /non-default data/i)
    }

    // 3. Symlinked alias to real default root: canonicalised path is passed identically to BOTH host and engine
    const hAlias = makeTempHomeBootHarness({
      platform,
      startAtLogin: true,
      createDefaultDataDir: true,
      env: ({ home, userData }) => {
        const aliasProfile = path.join(home, 'profile-alias')
        fs.symlinkSync(userData, aliasProfile, linkType)
        return { ORGTREE_V2_DATA: path.join(aliasProfile, 'data') }
      },
    })
    assert.equal(await hAlias.ctx.runBootAttached(), true, `${platform}: verified alias to default root registers`)
    const canonicalDefault = fs.realpathSync.native(hAlias.defaultDataFolder)
    assert.equal(hAlias.ctx.getEngineDataRoot(), canonicalDefault, `${platform}: engine receives canonicalised path`)
    assert.equal(hAlias.ctx.getUnixBootInputs()?.dataRoot, canonicalDefault, `${platform}: host receives exact same canonicalised path`)
  }
})

test('early login path: macOS alternate root with OBS present makes zero setLoginItemSettings calls; empty/whitespace overrides are consistent; Windows traces stay identical', async () => {
  async function runEarlyStartup({ platform, env, storedStartAtLogin, processes }) {
    const homeNative = fs.realpathSync.native(fs.mkdtempSync(path.join(dir, `early-${platform}-`)))
    const userData = path.join(homeNative, 'Orgtree v2')
    fs.mkdirSync(path.join(userData, 'data'), { recursive: true })
    let prefs = { startAtLogin: storedStartAtLogin, streamerMode: false }
    const loginCalls = []
    const willQuit = []
    const declarations = sliceMain('  const loginPreference = () => {', '  // "RUN ON BOOT"')
    const order = sliceMain("    app.on('will-quit', () => preferences.flushSync())\n", '    void reconcileRunOnStartup()')
    const snippet = transformSync([
      'let unixStartupDisabled = false;',
      'let effectiveTheme;',
      declarations,
      'this.run = async () => {',
      order.replace("app.on('will-quit', () => preferences.flushSync())", ''),
      '  return { unixStartupDisabled };',
      '};',
    ].join('\n'), { loader: 'ts', target: 'node22' }).code
    const ctx = {
      fs,
      path,
      process: { platform, env, execPath: '/Applications/Orgtree.app/Contents/MacOS/Orgtree' },
      defaultUserData: userData,
      identity: { appId: 'com.maurdekye.orgtree', ownDataRootOnly: false },
      app: {
        isPackaged: true,
        on: (event, fn) => { if (event === 'will-quit') willQuit.push(fn) },
        getPath: name => { assert.equal(name, 'userData'); return userData },
        setLoginItemSettings: opts => { loginCalls.push(opts.openAtLogin) },
      },
      preferences: {
        get: () => ({ ...prefs }),
        set: patch => { prefs = { ...prefs, ...patch }; return { ...prefs } },
      },
      engine: { origin: '', token: '' },
      resolveUnixStartupOwnership: boot.resolveUnixStartupOwnership,
      isNonDefaultDataRoot: boot.isNonDefaultDataRoot,
      StreamerAuto: streamerAutoMod.StreamerAuto,
      settleStartupVerdict: streamerAutoMod.settleStartupVerdict,
      createProcessLister: endpoint => streamerAutoMod.createProcessLister(endpoint, {
        fallback: async () => new Set(processes),
      }),
      nativeStreamerOn: () => prefs.streamerMode === true,
      setNativeStreamer: () => {},
      closeTrayPopup: () => {},
      rebuildTray: () => {},
      notifications: { configure: () => {} },
      broadcastAll: () => {},
      console,
    }
    vm.runInNewContext(snippet, ctx)
    try {
      const state = await ctx.run()
      return { loginCalls, prefs, unixStartupDisabled: state.unixStartupDisabled }
    } finally {
      for (const fn of willQuit) fn()
    }
  }

  const altMac = fs.realpathSync.native(fs.mkdtempSync(path.join(dir, 'alt-mac-obs-')))
  // macOS alternate root + OBS present -> StreamerAuto saves its first preference, yet ZERO login-item calls occur
  for (const storedStartAtLogin of [false, true]) {
    const r = await runEarlyStartup({
      platform: 'darwin',
      env: { ORGTREE_V2_DATA: altMac },
      storedStartAtLogin,
      processes: ['obs'],
    })
    assert.equal(r.prefs.streamerMode, true, `stored=${storedStartAtLogin}: StreamerAuto really saved its first preference`)
    assert.equal(r.unixStartupDisabled, true)
    assert.deepEqual(r.loginCalls, [], `macOS alternate root + OBS + stored=${storedStartAtLogin}: must make ZERO setLoginItemSettings calls`)
  }

  // Empty and whitespace ORGTREE_V2_DATA treated consistently as unset in early startup AND bootAttached
  for (const blank of ['', '   ']) {
    for (const platform of ['linux', 'darwin']) {
      const early = await runEarlyStartup({
        platform,
        env: { ORGTREE_V2_DATA: blank },
        storedStartAtLogin: true,
        processes: ['app'],
      })
      assert.equal(early.unixStartupDisabled, false, `${platform} blank=${JSON.stringify(blank)}: early guard treats blank as unset`)
      const h = makeTempHomeBootHarness({
        platform,
        startAtLogin: true,
        createDefaultDataDir: true,
        env: { ORGTREE_V2_DATA: blank },
      })
      assert.equal(h.ctx.getUnixStartupDisabled(), false, `${platform} blank=${JSON.stringify(blank)}: final switch agrees`)
      assert.equal(await h.ctx.runBootAttached(), true, `${platform} blank=${JSON.stringify(blank)}: bootAttached agrees`)
      assert.equal(h.ctx.getEngineDataRoot(), path.join(h.userData, 'data'), `${platform} blank=${JSON.stringify(blank)}: engine gets effective default root`)
    }
  }

  // Windows parity: unchanged login-item call traces for both stored values and quiet/OBS conditions
  for (const storedStartAtLogin of [false, true]) {
    const quiet = await runEarlyStartup({ platform: 'win32', env: { ORGTREE_V2_DATA: altMac }, storedStartAtLogin, processes: ['app'] })
    const obs = await runEarlyStartup({ platform: 'win32', env: { ORGTREE_V2_DATA: altMac }, storedStartAtLogin, processes: ['obs'] })
    assert.deepEqual(quiet.loginCalls, [storedStartAtLogin], `win32 quiet stored=${storedStartAtLogin}`)
    assert.deepEqual(obs.loginCalls, [storedStartAtLogin, storedStartAtLogin], `win32 OBS stored=${storedStartAtLogin}`)
  }
})

test('prerelease and dev builds keep skipping boot registration untouched', async () => {
  const sentinelUnit = '[Unit]\nDescription=Keep Untouched\n'
  for (const overrides of [
    { version: '4.6.9-alpha.1' },
    { appId: 'com.maurdekye.orgtree.dev' },
    { packaged: false },
  ]) {
    const h = makeTempHomeBootHarness({
      platform: 'linux',
      startAtLogin: true,
      seedFiles: { '.config/systemd/user/orgtree-engine.service': sentinelUnit },
      ...overrides,
    })
    assert.equal(await h.ctx.runBootAttached(), false)
    assert.equal(fs.readFileSync(path.posix.join(h.home, '.config/systemd/user/orgtree-engine.service'), 'utf8'), sentinelUnit)
    assert.deepEqual(h.calls, [])
  }
})

test('blank or whitespace ORGTREE_V2_DATA with missing saved folder shows recovery with zero mkdir calls, and non-default profile resolves its own data folder', async () => {
  for (const platform of ['linux', 'darwin']) {
    const missingBase = fs.realpathSync.native(fs.mkdtempSync(path.join(dir, `offline-vol-${platform}-`)))
    const missingSavedRoot = path.join(missingBase, 'unmounted-primary')
    assert.equal(fs.existsSync(missingSavedRoot), false, 'precondition: saved volume is missing')

    // 1. Offline saved folder: absent, "", and "   " all trigger missing-folder recovery with ZERO mkdir calls
    for (const [label, val] of [['absent', undefined], ['empty', ''], ['spaces', '   ']]) {
      const h = makeTempHomeBootHarness({
        platform,
        startAtLogin: true,
        createDefaultDataDir: true,
        savedDataLocation: missingSavedRoot,
        env: val === undefined ? {} : { ORGTREE_V2_DATA: val },
      })
      const flow = await h.ctx.runStartupFlow()
      assert.equal(h.ctx.getFromEnv(), false, `${platform} ${label}: isDataRootFromEnv must be false`)
      assert.equal(h.ctx.getCustomDataRoot(), true, `${platform} ${label}: customDataRoot must be true`)
      assert.equal(h.ctx.getEngineDataRoot(), path.normalize(missingSavedRoot), `${platform} ${label}: keeps configured saved root`)
      assert.equal(flow.recovery, true, `${platform} ${label}: must show missing-folder recovery screen`)
      assert.equal(flow.attached, false, `${platform} ${label}: must not proceed to boot registration while missing`)
      assert.deepEqual(h.createdDirs, [], `${platform} ${label}: zero mkdir calls`)
      assert.equal(fs.existsSync(missingSavedRoot), false, `${platform} ${label}: missing folder was not recreated on disk`)
      assert.deepEqual(h.calls, [], `${platform} ${label}: zero service calls`)
    }

    // 2. Non-default profile with blank/3-space ORGTREE_V2_DATA resolves its own data folder (never passes blank path to engine)
    const otherProfile = fs.realpathSync.native(fs.mkdtempSync(path.join(dir, `other-prof-blank-${platform}-`)))
    for (const [label, val] of [['absent', undefined], ['empty', ''], ['spaces', '   ']]) {
      const h = makeTempHomeBootHarness({
        platform,
        startAtLogin: true,
        createDefaultDataDir: true,
        activeProfile: otherProfile,
        env: { ORGTREE_V2_PROFILE: otherProfile, ...(val === undefined ? {} : { ORGTREE_V2_DATA: val }) },
      })
      assert.equal(h.ctx.getUnixStartupDisabled(), true, `${platform} non-default ${label}: switch disabled`)
      assert.equal(h.ctx.getFromEnv(), false, `${platform} non-default ${label}: blank data override is unset`)
      assert.equal(h.ctx.getEngineDataRoot(), path.join(otherProfile, 'data'), `${platform} non-default ${label}: engine gets profile's own data dir`)
      assert.equal(await h.ctx.runBootAttached(), false, `${platform} non-default ${label}: skips boot registration`)
      assert.deepEqual(h.createdDirs, [], `${platform} non-default ${label}: zero mkdir calls`)
      assert.deepEqual(h.calls, [], `${platform} non-default ${label}: zero service calls`)
    }
  }
})

test('Windows dev parity: unpackaged whitespace-only ORGTREE_V2_PROFILE stays rejected on Windows and treated as unset on Linux/macOS', () => {
  const line = mainSource.split(/\r?\n/).find(l => l.includes('!app.isPackaged') && l.includes('ORGTREE_V2_PROFILE'))
  assert.ok(line, 'bootstrap profile override line exists in index.ts')
  const jsLine = transformSync(line, { loader: 'ts', target: 'node22' }).code
  function runBootstrap({ platform, isPackaged, value }) {
    const setPaths = []
    const ctx = {
      app: { isPackaged, setPath: (name, p) => setPaths.push([name, p]) },
      process: { platform, env: value === undefined ? {} : { ORGTREE_V2_PROFILE: value } },
      path: platform === 'win32' ? path.win32 : path.posix,
      os: { homedir: () => (platform === 'win32' ? 'C:\\Users\\fixture' : '/home/fixture') },
      validateDataRoot: policy.validateDataRoot,
    }
    vm.runInNewContext(jsLine, ctx)
    return setPaths
  }
  // Windows dev: whitespace-only profile is rejected by validateDataRoot (exact 4.6.8 / 6a9cf2d behavior)
  assert.throws(() => runBootstrap({ platform: 'win32', isPackaged: false, value: '   ' }), /V2 data root must be absolute/)
  assert.deepEqual(runBootstrap({ platform: 'win32', isPackaged: false, value: '' }), [])
  assert.deepEqual(runBootstrap({ platform: 'win32', isPackaged: true, value: '   ' }), [])
  // Linux and macOS dev: empty and whitespace-only profile treated as unset
  for (const platform of ['linux', 'darwin']) {
    assert.deepEqual(runBootstrap({ platform, isPackaged: false, value: '' }), [], `${platform}: empty profile unset`)
    assert.deepEqual(runBootstrap({ platform, isPackaged: false, value: '   ' }), [], `${platform}: whitespace profile unset`)
    assert.throws(() => runBootstrap({ platform, isPackaged: false, value: 'relative/profile' }), /V2 data root must be absolute/)
  }
})

test('main and preload wire desktop:startup-capability for the startup switch guard', () => {
  const preload = fs.readFileSync('apps/desktop/preload/index.ts', 'utf8')
  assert.match(mainSource, /handleApp\('desktop:startup-capability', \(\): StartupCapability =>/)
  assert.match(preload, /getStartupCapability: \(\) => ipcRenderer\.invoke\('desktop:startup-capability'\)/)
  assert.match(preload, /platform: process\.platform,/)
})
