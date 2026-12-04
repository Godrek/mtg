// Generate the native reference with MTG_R1_PARITY_DIR set during the web crate test.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { DecisionBranch } = require(path.resolve(process.argv[2]));
const read = name => fs.readFileSync(path.join(process.argv[3], name), "utf8");
let branch = DecisionBranch.restore(read("initial.json"));
for (const [fixture, index] of [[1, 0], [2, 1], [3, 4]]) {
  branch.start(branch.revision(), fixture);
  const saved = branch.snapshot();
  const expected = branch.request();
  branch.free();
  branch = DecisionBranch.restore(saved);
  assert.equal(branch.request(), expected);
  const answer = JSON.stringify(JSON.parse(expected).options[index]);
  assert.throws(() => branch.respond(branch.revision() - 1, answer));
  assert.equal(branch.request(), expected);
  branch.respond(branch.revision(), answer);
  branch.undo(branch.revision());
  branch.respond(branch.revision(), answer);
}
// Preserve u64 numbers when comparing JSON across targets.
function lossless(raw) {
  return JSON.parse(raw, (_key, value, context) =>
    typeof value === "number" ? context.source : value);
}
function snapshot(raw) {
  const data = lossless(raw);
  data.game = lossless(data.game);
  return data;
}
assert.deepEqual(snapshot(branch.snapshot()), snapshot(read("native.json")));
branch.free();
console.log("R1 native and WASM snapshots match after all three decisions.");
