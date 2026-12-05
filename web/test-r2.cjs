// Replay the same real land play, trigger resolution, save and undo on WASM.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { WebSession } = require(path.resolve(process.argv[2]));
const read = name => fs.readFileSync(path.join(process.argv[3], name), "utf8");
function lossless(raw) {
  return JSON.parse(raw, (_key, value, context) =>
    typeof value === "number" ? context.source : value);
}
const opening = WebSession.newRulesV2("flubs", 431);
assert.deepEqual(lossless(opening.exportSave()), lossless(read("opening.json")));
opening.free();
let game = WebSession.fromRulesV2Save(read("initial.json"));
function view() { return JSON.parse(game.view()); }
function apply(kind) {
  const current = view();
  const action = current.actions.find(a => a.kind === kind);
  assert.ok(action, kind);
  game.apply(current.revision, action.id);
}
apply("land");
for (let i = 0; i < 4 && view().decision_chooser === null; i++) apply("pass");
const pending = game.exportSave();
assert.deepEqual(lossless(pending), lossless(read("pending.json")));
game.free();
game = WebSession.fromRulesV2Save(pending);
assert.equal(view().decision_chooser, 0);
assert.deepEqual(view().actions, []);
assert.equal(game.decisionRequest(1), "null");
const request = JSON.parse(game.decisionRequest(0));
const treasure = request.labels.indexOf("Treasure");
assert.ok(treasure >= 0);
const revision = view().revision;
assert.throws(() => game.apply(revision, 0));
assert.throws(() => game.respondDecision(revision, request.revision, 1, treasure));
assert.throws(() => game.respondDecision(revision, request.revision, 0, request.options.length));
assert.deepEqual(lossless(game.exportSave()), lossless(pending));
game.respondDecision(revision, request.revision, 0, treasure);
assert.ok(view().battlefield.some(card => card.name === "Treasure"));
game.undo(view().revision);
assert.throws(() => game.respondDecision(revision, request.revision, 0, treasure));
const replay = JSON.parse(game.decisionRequest(0));
assert.ok(replay.revision > request.revision);
game.respondDecision(view().revision, replay.revision, 0, treasure);
assert.deepEqual(lossless(game.exportSave()), lossless(read("native.json")));
game.free();
console.log("R2 gameplay snapshots match at the decision and after restore, undo, and replay.");
