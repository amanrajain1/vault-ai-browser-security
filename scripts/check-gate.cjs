const assert = require("node:assert/strict");
const fs = require("node:fs");
const ts = require("typescript");
const { renderToStaticMarkup } = require("react-dom/server");
const events = {};
let calls = 0, fail = false;
const mock = {
  listen: async (name, fn) => { events[name] = fn; },
  invoke: async () => { calls++; if (fail) throw Error("offline"); return null; },
  createStore: state => ({
    get: () => state,
    set: change => Object.assign(state, typeof change === "function" ? change(state) : change),
  }),
  useStore: store => store.get(),
};
function load(path, deps) {
  const code = ts.transpileModule(fs.readFileSync(path, "utf8"), {
    fileName: path,
    compilerOptions: { module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.ReactJSX, target: ts.ScriptTarget.ES2020 },
  }).outputText;
  const exports = {};
  new Function("exports", "require", code)(exports, name => deps[name] || mock);
  return exports;
}
const api = load("src/lib/firewall.ts", {});
const card = load("src/components/GateCard.tsx", {
  "../lib/firewall": api, "react/jsx-runtime": require("react/jsx-runtime"),
}).default;
const render = () => renderToStaticMarkup(card());
(async () => {
  await api.initFirewall();
  const add = req => events["gate:request"]({ payload: { tool: "save_note", ...req } });
  const resolve = (id,status) => events["gate:resolved"]({payload:{id,status}});
  add({id:"empty"});
  assert.match(render(), /disabled=""/);
  resolve("empty","expired");
  assert.match(render(), /expired/);
  add({id:"a", note_content:"<strong>sample</strong>", note_source:"https://source.example"});
  assert.match(render(), /&lt;strong&gt;sample/);
  assert.match(render(), /source.example/);
  await Promise.all([api.approveGate("a"),api.denyGate("a")]);
  assert.equal(calls,1);
  add({id:"b"});
  fail = true;
  await api.denyGate("b");
  assert.equal(api.gateStore.get().requests.length,1);
  assert.match(render(), /role="alert"/);
  fail = false;
  await api.denyGate("b");
  assert.equal(api.gateStore.get().requests.length,0);
  resolve("b","audit_error");
  assert.match(render(), /Audit update failed/);
  console.log("Gate rendering and decision checks passed");
})().catch(e => {console.error(e); process.exitCode = 1;});
