import test from "node:test";
import assert from "node:assert/strict";
import { Scorecard } from "../bench/lib/scorecard.mjs";

test("[GOV-008] strict benchmark acceptance requires every mandatory observation to pass", () => {
  const complete = new Scorecard();
  complete.check("first", "Observed behavior", "must", "expected result", true, "observed");
  complete.skip("optional", "Unavailable optional integration", "scored", "available", "not configured");
  assert.equal(complete.summary().mustPassComplete, true);

  const incomplete = new Scorecard();
  incomplete.check("first", "Observed behavior", "must", "expected result", true, "observed");
  incomplete.skip("required", "Unavailable required integration", "must", "available", "not configured");
  assert.equal(incomplete.summary().must.fail, 0);
  assert.equal(incomplete.summary().mustPassComplete, false);
  assert.match(incomplete.summary().verdict, /INCOMPLETE/);

  const failed = new Scorecard();
  failed.check("required", "Observed failure", "must", "expected result", false, "unexpected result");
  assert.equal(failed.summary().mustPassComplete, false);
});
