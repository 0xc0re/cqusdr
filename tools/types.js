// What tools/types.sh and tools/ts-same.py need to know about scripts, from TypeScript's own parser.
//
//   count [--check]     refuse JavaScript and `any`, and compare the casts of each file with tools/casts.txt
//   list [FILE]         every cast
//   same OLD NEW NAME ...    whether two scripts do the same; types in OLD are taken out if it is a .ts
import { stripTypeScriptTypes } from 'node:module';
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { relative, resolve } from 'node:path';
import { API, TypeFlags } from 'typescript/sync';
import { SyntaxKind as K } from 'typescript/ast';
import { isTypeNode } from 'typescript/ast/is';

const COUNTS = 'tools/casts.txt';
const HEAD = '# Casts in the modules of the page. Written by tools/types.sh; do not edit.\n';
const api = new API();

/** Everything directly in a node, in the order of the text. */
function children(node) {
  const all = [];
  node.forEachChild((child) => void all.push(child));
  return all.sort((a, b) => a.pos - b.pos || a.end - b.end);
}
function parsed(name, text) { return api.createSourceFile(`/${name}`, text).sourceFile; }
/** Line and column of a place, as people count them. */
function place(text, at) { const lines = text.slice(0, at).split('\n'); return `${lines.length}:${lines.at(-1).length + 1}`; }

// ---------- how often the checks are gotten around ----------
/** `import { type A } from './a.js'`: what is left of it is `import { } from './a.js'`. */
function loadsForTypes(node) {
  if (node.kind !== K.ImportDeclaration && node.kind !== K.ExportDeclaration || !node.moduleSpecifier) return false;
  const text = node.getText().replace(/\/\*[^]*?\*\/|\/\/.*/g, ' '), [, names] = /^(?:import|export)\s*\{([^}]*)\}/.exec(text) ?? [];
  return names != null && names.split(',').every((one) => !one.trim() || /^type\s+(?!as\s+\S+$)\S/.test(one.trim()));
}
function ways(name) {
  const text = readFileSync(name, 'utf8'), refused = [], casts = [];
  const visit = (node) => {
    const at = node.getStart();
    if (node.kind === K.AnyKeyword) refused.push([at, '`any` switches the checks off. Say what it is, or `unknown` until it was looked at']);
    else if (node.kind === K.AsExpression && node.type.getText() !== 'const') casts.push([node.type.getStart(), `as ${node.type.getText()}`]);
    else if (node.kind === K.TypeAssertionExpression) casts.push([at, `<${node.type.getText()}>`]);
    else if (node.kind === K.NonNullExpression) casts.push([node.end - 1, node.getText()]);
    else if (node.kind === K.ExclamationToken) casts.push([at, `${node.parent.name?.getText()}!`]);
    else if (loadsForTypes(node)) refused.push([at, 'the browser would load this file only for its types. Write `import type` or `export type`']);
    children(node).forEach(visit);
  };
  visit(parsed(name, text));
  for (const m of text.matchAll(/(?:\/\/|\/\*)[\s*/]*@ts-(ignore|nocheck|expect-error)\b/g)) {
    if (m[1] === 'expect-error') casts.push([m.index, '@ts-expect-error']);
    else refused.push([m.index, `@ts-${m[1]} hides whatever is wrong. If it has to be, @ts-expect-error fails once it is not needed`]);
  }
  const told = (all) => all.sort((a, b) => a[0] - b[0]).map(([at, what]) => `${name}:${place(text, at)}: ${what.replace(/\s+/g, ' ')}`);
  return { refused: told(refused), casts: told(casts) };
}
/** Each `any` that nobody wrote: what TypeScript's own words for the browser give, or what stands for a module it can't
 *  find. It is refused where it is read, unless it goes where `unknown` was asked for, or into a cast, which is counted. */
function comesAsAny(project) {
  const shot = api.createSnapshot({ openProjects: [resolve(project)] }), [{ program, checker }] = shot.getProjects(), known = new Map(), found = [];
  const isAny = (type, deep = 0) => {
    if (!type || deep > 8) return false;
    if (!known.has(type.id)) {
      known.set(type.id, false); // one that has itself in it
      const parts = type.isUnionType() || type.isIntersectionType() ? type.getTypes() : type.isTypeReference() ? checker.getTypeArguments(type) : [];
      known.set(type.id, !!(type.flags & TypeFlags.Any) || parts.some((part) => isAny(part, deep + 1)));
    }
    return known.get(type.id);
  };
  for (const name of program.getRootFileNames()) {
    const file = program.getSourceFile(name), read = [];
    if (file.isDeclarationFile) continue;
    const visit = (node) => {
      if (isTypeNode(node) || node.kind === K.ImportDeclaration || node.kind === K.ExportDeclaration) return;
      if (READS.has(node.kind) && !isNamed(node)) read.push(node);
      children(node).forEach(visit);
    };
    visit(file);
    const types = checker.getTypeAtLocation(read), told = new Map();
    read.forEach((node, n) => {
      if (node.parent.kind === K.AsExpression || !isAny(types[n])) return;
      const asked = checker.getContextualType(node);
      // Of `a.b.c` the innermost counts, which comes last.
      if (!asked || !(asked.flags & TypeFlags.Unknown)) told.set(node.getStart(), node);
    });
    for (const [at, node] of told) found.push(`${relative('.', name)}:${place(file.text, at)}: this is \`any\` though nobody wrote it: ${node.getText().replace(/\s+/g, ' ').slice(0, 60)}. Say what it is, or \`unknown\` until it was looked at`);
  }
  shot.dispose();
  return found;
}
const READS = new Set([K.Identifier, K.PropertyAccessExpression, K.ElementAccessExpression, K.CallExpression, K.AwaitExpression]);
/** Whether it only gives something its name, or gets a value instead of being read. */
function isNamed(node) {
  const up = node.parent;
  if (up.kind === K.BinaryExpression) return up.left === node && up.operatorToken.kind === K.EqualsToken;
  return node.kind === K.Identifier && (up.name === node || up.propertyName === node) && up.kind !== K.ShorthandPropertyAssignment;
}
/** Modules that aren't TypeScript. */
const strangers = () => readdirSync('web').filter((f) => /\.[cm]?jsx?$/.test(f)).sort().map((f) => `web/${f}:1:1: a module of the page is TypeScript: call it ${f.replace(/\..*$/, '.ts')}`);
function sources() {
  return ['web', 'web/types'].flatMap((folder) => readdirSync(folder).filter((f) => f.endsWith('.ts')).sort().map((f) => `${folder}/${f}`));
}

function count(check) {
  const found = new Map(sources().map((name) => [name, ways(name)])), before = new Map();
  for (const line of existsSync(COUNTS) ? readFileSync(COUNTS, 'utf8').split('\n') : []) {
    const m = /^(\S+) (\d+)$/.exec(line);
    // After a merge a file may be there twice. The lower one counts.
    if (m) before.set(m[1], Math.min(before.get(m[1]) ?? Infinity, +m[2]));
  }
  const written = [...found.values()].flatMap((f) => f.refused), refused = [...strangers(), ...written, ...['tsconfig.json', 'web/types/tsconfig.json'].flatMap(comesAsAny)];
  for (const line of refused) console.log(line);
  const sum = (numbers) => [...numbers].reduce((a, b) => a + b, 0), all = sum([...found.values()].map((f) => f.casts.length));
  const was = sum(before.values()), now = sum([...before.keys()].map((name) => found.get(name)?.casts.length ?? 0));
  if (now > was) {
    console.log(`${now} casts in the files that ${COUNTS} knows, and there were ${was}. More than before are in:`);
    for (const [name, { casts }] of found) if (casts.length > (before.get(name) ?? Infinity)) console.log(`${name}: ${casts.length}, before ${before.get(name)}\n  ${casts.join('\n  ')}`);
  }
  if (refused.length || now > was) return false;
  const lines = HEAD + [...found].map(([name, { casts }]) => `${name} ${casts.length}\n`).join('');
  if (!existsSync(COUNTS) || readFileSync(COUNTS, 'utf8') !== lines) {
    if (check) { console.log(`${COUNTS} is out of date: run tools/types.sh`); return false; }
    writeFileSync(COUNTS, lines);
    console.log(`${COUNTS} is written anew`);
  }
  console.log(`${found.size} files with types, ${all} casts`);
  return true;
}

// ---------- whether two scripts do the same ----------
const LISTS = new Set([K.SourceFile, K.Block, K.CaseClause, K.DefaultClause]);
/** Where white space and signs belong to what is said. */
const WHOLE = new Set([K.StringLiteral, K.NoSubstitutionTemplateLiteral, K.TemplateHead, K.TemplateMiddle, K.TemplateTail, K.RegularExpressionLiteral]);
/** A script without what makes no difference: white space, comments, a comma at the end, a `;` too many. */
function* parts(node, text) {
  let at = node.getStart();
  yield { what: `<${K[node.kind]}`, at };
  if (WHOLE.has(node.kind) || node.kind === K.EmptyStatement) yield { what: text.slice(at, node.end), at };
  else {
    for (const child of children(node)) {
      if (child.kind === K.EndOfFile || child.kind === K.SemicolonClassElement || (child.kind === K.EmptyStatement && LISTS.has(node.kind))) continue;
      yield { what: between(text.slice(at, child.getStart()), node.kind), at };
      yield* parts(child, text);
      at = child.end;
    }
    yield { what: between(text.slice(at, node.end), node.kind), at };
  }
  yield { what: '>', at: node.end };
}
/** What stands between the parts of something: signs, such as `=>`, and words, such as `return`. */
function between(text, kind) {
  const bare = text.replace(/\/\*[^]*?\*\/|\/\/.*/g, ' ').replace(/\s+/g, ' ').trim().replace(/,(?= ?[)}\]])/g, '');
  return (kind === K.ForStatement ? bare : bare.replaceAll(';', '')).replaceAll(' ', '');
}
function different(old, now, name) {
  const texts = [old, now].map((file) => { const text = readFileSync(file, 'utf8'); return file.endsWith('.ts') ? stripTypeScriptTypes(text) : text; });
  const [a, b] = texts.map((text, n) => [...parts(parsed(`${n}.ts`, text), text)]);
  const n = b.findIndex((part, i) => part.what !== a[i]?.what), at = n < 0 && a.length > b.length ? b.length : n;
  if (at < 0) return null;
  const near = (all, text) => { const from = (all[at] ?? all.at(-1)).at; return text.slice(from, from + 60).trim().split('\n')[0]; };
  return `${name}:${place(texts[1], (b[at] ?? b.at(-1)).at)}: was “${near(a, texts[0])}”, is “${near(b, texts[1])}”`;
}

const [what, ...given] = process.argv.slice(2);
let good = true;
if (what === 'count') good = count(given[0] === '--check');
else if (what === 'list') { for (const name of sources()) if (!given[0] || given[0] === name) for (const line of ways(name).casts) console.log(line); }
else if (what === 'same') {
  for (let i = 0; i + 2 < given.length; i += 3) { const found = different(...given.slice(i, i + 3)); if (found) { good = false; console.log(found); } }
} else throw new Error(`there is no ${what}`);
api.close();
process.exitCode = good ? 0 : 1;
