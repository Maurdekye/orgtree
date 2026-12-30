import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..')

test('main/index.ts wires .mailhub-invite double-click open via held open-invite-file event', () => {
  const mainSrc = fs.readFileSync(path.join(ROOT, 'apps', 'desktop', 'main', 'index.ts'), 'utf8')
  assert.match(mainSrc, /open-invite-file/, 'main/index.ts must register open-invite-file in HELD_EVENT_TYPES')
  assert.match(mainSrc, /app\.on\('open-file'/, 'main/index.ts must handle macOS open-file for .mailhub-invite')
  assert.ok(
    fs.existsSync(path.join(ROOT, 'apps', 'desktop', 'main', 'invite-file.ts')),
    'apps/desktop/main/invite-file.ts must exist',
  )
})

test('Windows NSIS, macOS electron-builder, and Linux desktop register .mailhub-invite without forcing default', () => {
  const nsh = fs.readFileSync(path.join(ROOT, 'build', 'installer.nsh'), 'utf8')
  assert.match(nsh, /Orgtree\.MailhubInvite/, 'build/installer.nsh must register Orgtree.MailhubInvite ProgId')
  assert.match(nsh, /\.mailhub-invite\\OpenWithProgids/, 'build/installer.nsh must register under OpenWithProgids')
  assert.doesNotMatch(
    nsh,
    /WriteRegStr\s+SHELL_CONTEXT\s+"Software\\Classes\\\.mailhub-invite"\s+""\s+"Orgtree\.MailhubInvite"/,
    'build/installer.nsh must NOT overwrite .mailhub-invite (Default) ProgId',
  )

  const macCfg = fs.readFileSync(path.join(ROOT, '.github', 'ci', 'macos', 'electron-builder.macos.cjs'), 'utf8')
  assert.match(macCfg, /mailhub-invite/, 'macOS electron-builder config must register mailhub-invite association')
  assert.match(macCfg, /Alternate/, 'macOS fileAssociation must use Alternate rank so OS chooses default')

  const linuxLink = fs.readFileSync(path.join(ROOT, 'apps', 'desktop', 'main', 'orgtree-link-linux.ts'), 'utf8')
  assert.match(linuxLink, /mailhub-invite/, 'orgtree-link-linux.ts must register .mailhub-invite MIME type')
})

test('the two invites to an Orgtree open by double-click on all three systems', () => {
  const read = (...at) => fs.readFileSync(path.join(ROOT, ...at), 'utf8')
  const nsh = read('build', 'installer.nsh')
  const configs = [read('.github', 'ci', 'linux', 'electron-builder.linux.cjs'), read('.github', 'ci', 'macos', 'electron-builder.macos.cjs')]
  const linux = read('apps', 'desktop', 'main', 'orgtree-link-linux.ts')
  for (const [ext, id] of [['org-invite', 'Orgtree.OrgInvite'], ['orgtree-invite', 'Orgtree.OrgtreeInvite']]) {
    assert.ok(nsh.includes(`"Software\\Classes\\.${ext}" "" "${id}"`), `the Windows installer registers .${ext}`)
    assert.ok(nsh.includes(`DeleteRegKey SHELL_CONTEXT "Software\\Classes\\${id}"`), `and its uninstaller takes ${id} away`)
    for (const config of configs) assert.ok(config.includes(`ext: '${ext}'`), `both electron-builder configs associate .${ext}`)
    assert.ok(linux.includes(`ext: '${ext}'`), `an AppImage registers .${ext}`)
  }
  const main = read('apps', 'desktop', 'main', 'invite-file.ts')
  assert.match(main, /'\.mailhub-invite', '\.org-invite', '\.orgtree-invite'/, 'the app takes all three from the command line')
})
