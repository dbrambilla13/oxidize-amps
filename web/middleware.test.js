// node --test web
import assert from "node:assert/strict";
import { test } from "node:test";
import middleware from "./middleware.js";

const ask = async (cookie, players, user) => {
  process.env.PLAYERS = players;
  globalThis.fetch = async () => Response.json(user ?? {}, { status: user ? 200 : 403 });
  const answer = await middleware(new Request("https://x/amp_bg.wasm", { headers: { cookie } }));
  return answer?.status ?? "served";
};

test("only a listed account gets the app", async () => {
  assert.equal(await ask("", "me"), 401);
  assert.equal(await ask("token=bad", "me"), 401);
  assert.equal(await ask("a=b; token=x.y-z", "me", { id: "other" }), 403);
  assert.equal(await ask("a=b; token=x.y-z", "", { id: "me" }), 403);
  assert.equal(await ask("a=b; token=x.y-z", "", {}), 403);
  assert.equal(await ask("a=b; token=x.y-z", "you me", { id: "me" }), "served");
  assert.equal(await ask("token=x.y-z", "*", { id: "other" }), "served");
});
