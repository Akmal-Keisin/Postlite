// Exercise the production markup functions with hostile imported identifiers.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';

const source = fs.readFileSync(new URL('../ui/app.js', import.meta.url), 'utf8');
const declaration = (name) => {
  const start = source.indexOf(`function ${name}(`);
  assert.ok(start >= 0, name);
  return source.slice(start, source.indexOf('\n}', start) + 2);
};
const esc = source.slice(source.indexOf('const esc ='), source.indexOf('\n\n', source.indexOf('const esc =')));
const envRow = source.slice(source.indexOf('const envRowMarkup ='), source.indexOf('</div>`;', source.indexOf('const envRowMarkup =')) + 8);
const context = vm.createContext({});
vm.runInContext(`${esc}
const state = { expanded: new Set(), selected: null, tabs: [], workspaces: [] };
const activeReq = () => null;
const icon = () => '';
const envPreview = () => '';
${declaration('nodeMarkup')}
${declaration('envMarkup')}
${envRow}
`, context);
const attack = '\"><img src=x onerror="window.__injected=true">';
for (const expression of [
  `nodeMarkup({ id: attack, name: 'request', kind: 'request', method: 'GET' }, 0, attack)`,
  `nodeMarkup({ id: attack, name: 'folder', kind: 'folder' }, 0, attack)`,
  `envMarkup({ id: attack, name: 'environment' })`,
  `envRowMarkup({ id: attack, name: 'environment' }, false)`,
]) {
  context.attack = attack;
  const html = vm.runInContext(expression, context);
  assert.ok(!html.includes('<img'), `Imported identifier injected markup: ${expression}`);
  assert.ok(html.includes('&quot;&gt;&lt;img'), 'Identifier must survive as escaped attribute data');
}
console.log('PASS hostile request, folder, collection reference and environment IDs stay attribute data');
