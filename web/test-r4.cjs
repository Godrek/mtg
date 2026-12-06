// Run the native replay's commands through the actual WASM session bindings.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { WebSession } = require(path.resolve(process.argv[2]));
const read = name => fs.readFileSync(path.join(process.argv[3], name), "utf8");

function lossless(raw) {
  return JSON.parse(raw, (_key, value, context) =>
    typeof value === "number" ? context.source : value);
}

const native = lossless(read("native.json"));
let game = WebSession.fromRulesV2Save(read("initial.json"));
const view = () => JSON.parse(game.view());

function checkpoint(name) {
  const save = game.exportSave();
  assert.deepEqual(lossless(save), native[name].save, `${name} save`);
  assert.deepEqual(lossless(game.view()), native[name].view, `${name} view`);
  return save;
}

function apply(kind, ...objects) {
  const { revision, action_chooser: actor } = view();
  const actions = JSON.parse(game.actionRequest(actor));
  const action = actions.find(action =>
    action.kind === kind && action.objects.length === objects.length &&
    action.objects.every((id, index) => id === objects[index]));
  assert.ok(action, `missing ${kind} action for ${objects.join(", ")}`);
  game.applyForActor(revision, actor, action.id);
}

function restore(save) {
  game.free();
  game = WebSession.fromRulesV2Save(save);
}

checkpoint("initial");
const explore = view().hand.find(card => card.name === "Replay Explore").id;
const plains = view().hand.find(card => card.name === "Plains").id;
const source = view().battlefield.find(card => card.name === "Replay Reanimator").id;
const target = view().graveyard.find(card => card.name === "Replay Creature").id;
apply("land", plains);
assert.equal(view().land_plays, 0);
apply("cast", explore);
apply("pass");
checkpoint("explore");
assert.equal(view().land_plays, 1);
apply("land", view().hand.find(card => card.name === "Forest").id);
assert.equal(view().land_plays, 0);
apply("ability", source, target);
restore(checkpoint("targeted"));
checkpoint("target_restored");

apply("pass");
checkpoint("entered");
assert.equal(view().battlefield.find(card => card.id === target).tapped, true);
apply("pass");
restore(checkpoint("pending"));
checkpoint("restored");

assert.equal(view().decision_chooser, 0);
assert.equal(game.actionRequest(0), "[]");
assert.equal(game.decisionRequest(1), "null");
const request = JSON.parse(game.decisionRequest(0));
const treasure = request.labels.indexOf("Treasure");
assert.ok(treasure >= 0);
const revision = view().revision;
assert.throws(() => game.applyForActor(revision, 0, 0));
assert.throws(() => game.respondDecision(revision, request.revision, 1, treasure));
assert.throws(() => game.respondDecision(revision, request.revision, 0, request.options.length));
checkpoint("restored");

game.respondDecision(revision, request.revision, 0, treasure);
assert.ok(view().battlefield.some(card => card.name === "Treasure"));
checkpoint("answered");
game.undo(view().revision);
checkpoint("undone");
const replay = JSON.parse(game.decisionRequest(0));
assert.deepEqual(replay.options, request.options);
assert.ok(replay.revision > request.revision);
assert.throws(() => game.respondDecision(view().revision, request.revision, 0, treasure));
game.respondDecision(view().revision, replay.revision, 0, treasure);
restore(checkpoint("replayed"));
checkpoint("complete_restored");
game.free();
console.log("R4 native and WASM traces match for Explore, reanimation, save, undo, and replay.");
