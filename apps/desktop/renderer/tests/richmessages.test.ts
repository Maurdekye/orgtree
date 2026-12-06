// Rich messages in Orgtree (src/canvas/rich.ts, shared with Hubchat src/lib/rich.ts; docs/rich-messages.md).
// The rules (ported from Hubchat tools/rich.test.ts at d9d17bd, plus the double-backtick case), their
// rendering through md() on every surface, and the cost bound on adversarial bodies.
import './harness'
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { calloutAt, calloutStart, highlightAt, highlightStart, openTicks, spanAt, spanClassName, spanStart } from '../src/canvas/rich'
import { md } from '../src/canvas/shared'

// ---- the rules (Hubchat's tests, unchanged) ----------------------------------------------------

test("a callout: GitHub's five kinds, any case, an optional title, the quoted lines under it", () => {
  assert.deepEqual(calloutAt("> [!WARNING]\n> Deploys are frozen.\n> Until Monday.\nafter"),
    { raw: "> [!WARNING]\n> Deploys are frozen.\n> Until Monday.\n", kind: "warning", title: "", body: "Deploys are frozen.\nUntil Monday." });
  assert.deepEqual(calloutAt("> [!tip] Faster builds\n> Use `--release`."),
    { raw: "> [!tip] Faster builds\n> Use `--release`.", kind: "tip", title: "Faster builds", body: "Use `--release`." });
  for (const k of ["NOTE", "Important", "caution"]) assert.equal(calloutAt(`> [!${k}]`)?.kind, k.toLowerCase());
  // >no space, and a nested quote inside stays a quote
  assert.equal(calloutAt(">[!NOTE]\n>a\n>> b")?.body, "a\n> b");
});

test("not a callout: an unknown kind, a marker not at the quote's start, no quote", () => {
  for (const s of ["> [!TODO] x", "> see [!NOTE]", "[!NOTE] x", "> [NOTE] x", "    > [!NOTE] x", "text\n> [!NOTE]"])
    assert.equal(calloutAt(s), undefined, s);
});

test("a callout ends at the first unquoted line (no lazy continuation)", () => {
  assert.equal(calloutAt("> [!NOTE]\n> one\ntwo")?.body, "one");
});

test("where a callout starts", () => {
  assert.equal(calloutStart("> [!NOTE] x"), 0);
  assert.equal(calloutStart("para\n> [!CAUTION]\n> x"), 5);
  assert.equal(calloutStart("> a quote\n> [!NOTE] mid"), 10);
  assert.equal(calloutStart("a [!NOTE] in text"), undefined);
});

test("==highlight==", () => {
  assert.deepEqual(highlightAt("==ship it== now"), { raw: "==ship it==", text: "ship it" });
  assert.equal(highlightAt("==a==")?.text, "a");
  assert.equal(highlightAt("==**bold** too==")?.text, "**bold** too");
  for (const s of ["== a ==", "==a ==", "== a==", "===a===", "==a==b", "==a===", "==\n==", "====", "==a\nb=="])
    assert.equal(highlightAt(s), undefined, s);
});

test("comparisons and code-like text are never highlights", () => {
  for (const s of ["if a == b and c == d", "x==y==z", "a ===b=== c", "a == b==c", "foo==bar== baz"])
    assert.equal(highlightStart(s), undefined, s);
  assert.equal(highlightStart("see ==this== now"), 4);
  assert.equal(highlightStart("(==this==)"), 1);
});

test("[text]{.class}: only the listed classes", () => {
  assert.deepEqual(spanAt("[done]{.green} ok"), { raw: "[done]{.green}", text: "done", classes: ["green"] });
  assert.deepEqual(spanAt("[Big red]{.red .big}"), { raw: "[Big red]{.red .big}", text: "Big red", classes: ["red", "big"] });
  assert.deepEqual(spanAt("[see [1]]{.gray}")?.text, "see [1]");
  assert.deepEqual(spanAt("[x]{ .hl .hl }")?.classes, ["hl"]);
  for (const s of ["[x]{.pink}", "[x]{.red .onclick}", "[x]{red}", "[x]{#id}", "[x]{.red style=a}", "[x] {.red}", "[]{.red}", "[a\nb]{.red}", "[x](http://a){.red}", "[x]{.Red}"])
    assert.equal(spanAt(s), undefined, s);
});

test("where a span may start: an unescaped bracket (a hint; spanAt decides, so links and unknown classes stay text)", () => {
  assert.equal(spanStart("a [link](https://x) and [x]{.red}"), 2);
  assert.equal(spanStart("\\[x]{.red}"), undefined);
  assert.equal(spanStart("[x]{.nope} [y]{.big}"), 0);
  assert.equal(spanStart("no spans"), undefined);
});

test("a span's CSS classes come in a fixed order from the closed list", () => {
  assert.equal(spanClassName(["big", "red"]), "rx rx-red rx-big");
  assert.equal(spanClassName(["hl", "green"]), "rx rx-green rx-hl");
});

// ---- hand-in review (2026-12-06): cost and code-span precedence ----------------------------------

test("the rules stay cheap on adversarial text (no ReDoS): each call costs about the distance to what it finds", () => {
  // marked calls the start hooks once per text token, so a hook that scans the rest of the message makes a
  // render cubic: 32 KB of " ==a *b*" took 26 s to lex at 716670e.
  const n = 64000;
  const bodies = [" ==a".repeat(n / 4), "[a".repeat(n / 2), " ==a [x]{.red}".repeat(n / 14), "a\n\n".repeat(n / 3), "==" + "a ".repeat(n / 2), "> [!NOTE]\n" + "> ==a\n".repeat(n / 6), "[!".repeat(n / 2), "> [!NOTE]".repeat(n / 9)];
  const t0 = performance.now();
  for (const s of bodies) for (let i = 0; i < 40; i++) {
    const rest = s.slice((i * 977) % s.length);
    highlightStart(rest); highlightAt(rest); spanStart(rest); spanAt(rest); calloutStart(rest); calloutAt(rest);
  }
  const ms = performance.now() - t0;
  assert.ok(ms < 1500, `320 calls per rule on 64 KB took ${ms.toFixed(0)} ms`);
});

test("a highlight longer than 1000 characters stays as typed (bounds the search for its closing mark)", () => {
  assert.equal(highlightAt("==" + "a".repeat(1000) + "==")?.text.length, 1000);
  assert.equal(highlightAt("==" + "a".repeat(1001) + "=="), undefined);
});

test("code spans keep their precedence: a highlight or span never ends inside one", () => {
  // the first closing mark sits inside the code span, the second one after it
  assert.equal(highlightAt("==a `b== c` d== e")?.text, "a `b== c` d");
  assert.equal(highlightAt("==a `b== c` d"), undefined);
  assert.equal(highlightAt("==see `x`==")?.text, "see `x`");
  assert.equal(spanAt("[a `b]{.red} c`"), undefined);
  assert.equal(spanAt("[run `npm ci`]{.green}")?.text, "run `npm ci`");
});

test("a start is a cheap hint: the first place a rule could begin (marked asks the tokenizer to decide)", () => {
  assert.equal(highlightStart("\\==x=="), undefined);
  assert.equal(highlightStart("a ==b"), 2); // no closing mark: still only a hint
});

test("code spans pair backtick runs of equal length (CommonMark): double-backtick spans hold == and ]{ too", () => {
  assert.equal(openTicks("a `b` c"), 0)
  assert.equal(openTicks("a ``b ` c`` d"), 0)
  assert.equal(openTicks("a ``b"), 2)
  assert.equal(openTicks("it`s"), 1)
  // the gap Hubchat's odd-backtick count left: a closing mark inside a double-backtick code span
  assert.equal(highlightAt("==a ``b== c`` d== e")?.text, "a ``b== c`` d")
  assert.equal(highlightAt("==a ``b== c``"), undefined)
  assert.equal(highlightAt("==``x``==")?.text, "``x``")
  assert.equal(spanAt("[a ``b]{.red} c``"), undefined)
  assert.equal(spanAt("[run ``a ` b``]{.green}")?.text, "run ``a ` b``")
})

// ---- rendering through md(), the one pipeline every surface uses -------------------------------

const html = (source: string) => { const host = document.createElement('div'); host.innerHTML = md(source).__html; return host }
const words = (el: Element | null | undefined) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim()

test('a callout renders as its kind\'s box with an icon and its title (or the kind\'s name)', () => {
  const host = html('> [!WARNING] Deploy freeze\n> No merges to `main` until the ==signing fix== lands.\n\n> [!TIP]\n> Run the proof first.')
  const warn = host.querySelector('.callout.co-warning'), tip = host.querySelector('.callout.co-tip')
  assert.ok(warn && tip, host.innerHTML)
  assert.equal(words(warn!.querySelector('.callout-h')), 'Deploy freeze')
  assert.ok(warn!.querySelector('.callout-h svg path[d]'), 'icon')
  assert.equal(warn!.querySelector('code')?.textContent, 'main')
  assert.equal(warn!.querySelector('mark.rx.rx-hl')?.textContent, 'signing fix')
  assert.equal(words(tip!.querySelector('.callout-h')), 'Tip')
  assert.ok(!words(host).includes('[!'), 'the marker never shows')
  assert.equal(host.querySelectorAll('blockquote').length, 0)
})

test('the five kinds, any case; an unknown kind is an ordinary quote', () => {
  for (const k of ['NOTE', 'tip', 'Important', 'WARNING', 'caution']) assert.ok(html(`> [!${k}]\n> x`).querySelector('.callout.co-' + k.toLowerCase()), k)
  const todo = html('> [!TODO] x')
  assert.ok(todo.querySelector('blockquote') && !todo.querySelector('.callout'))
})

test('==highlight== and [text]{.class} spans render from the closed list only', () => {
  const host = html('==yes== [3 passed]{.green} [1 failed]{.red .hl} [Big]{.big .purple} [x]{.pink} a == b x==y==z')
  assert.equal(host.querySelector('mark.rx.rx-hl')?.textContent, 'yes')
  assert.equal(host.querySelector('span.rx.rx-green')?.textContent, '3 passed')
  assert.equal(host.querySelector('mark.rx.rx-red.rx-hl')?.textContent, '1 failed')
  assert.equal(host.querySelector('span.rx.rx-purple.rx-big')?.textContent, 'Big')
  assert.ok(words(host).includes('[x]{.pink} a == b x==y==z'), words(host))
})

test('look-alikes stay as typed: code, escapes, a typed tag; and nothing carries a style attribute', () => {
  const host = html('`==code==` and `[x]{.red}` and \\==no== and <mark>typed</mark> and <span style="color:red">x</span>\n\n```\n> [!NOTE] in a fence\n```')
  assert.equal(host.querySelectorAll('mark, .rx, .callout').length, 0, host.innerHTML)
  assert.ok(words(host).includes('<mark>typed</mark>'))
  assert.equal(host.querySelectorAll('[style]').length, 0)
  assert.ok(words(host.querySelector('pre')).includes('> [!NOTE] in a fence'))
})

test('math, links and mentions keep working beside the new syntax', () => {
  const host = html('==see $x^2$== and [a link](https://example.com) in [the docs]{.blue}')
  assert.ok(host.querySelector('mark.rx .katex'), host.innerHTML)
  assert.ok(host.querySelector('a[href="https://example.com"]'))
  assert.equal(host.querySelector('span.rx-blue')?.textContent, 'the docs')
})

// ---- cost ---------------------------------------------------------------------------------------

test('every adversarial 64 KB body renders through md() in under 2 s (no ReDoS)', () => {
  // Hubchat's received patch took 26-62 s on the first two; Orgtree's own inline math start hook took
  // 7 s on " $a *b*" before this change (it validated every later "$" on each text token).
  const n = 64000
  const costs: Record<string, number> = {}
  for (const unit of [' ==a *b*', ' ==a [x]{.red}', '[a', '> [!NOTE] x\n', ' $a *b*', ' ==a `b`', ' ==a ``b``']) {
    const src = unit.repeat(Math.ceil(n / unit.length)).slice(0, n)
    const t0 = performance.now(); md(src); costs[unit] = Math.round(performance.now() - t0)
  }
  assert.ok(Object.values(costs).every(ms => ms < 2000), JSON.stringify(costs))
})
