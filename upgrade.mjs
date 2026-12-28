import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { caller, connect, until } from "./scripts/webview.mjs";
const [browser, file] = process.argv.slice(2);
const page = await connect(browser);
await until("the start screen", () =>
  page.evaluate(`document.body.innerText.includes('Todo funciona')`),
);
const call = caller(page);
const projects = await call("projects_list");
assert.equal(projects.length, 1);
const { items } = await call("instances_list", { projectId: projects[0].id });
assert.equal(items.length, 1);
const { items: messages } = await call("messages_list", { instanceId: items[0].id });
const plain = (text) => text.replace(/[*\x60#\s-]/g, "");
const text = plain(messages[1].parts.at(-1).text);
const before = readFileSync(file, "utf8");
assert.ok(text.startsWith(before.slice(0, 300)), `${before}\n\n${text}`);
const found = await call("instances_search", { projectId: projects[0].id, words: "palabra" });
assert.equal(found.length, 1, "the old messages can be searched");
page.close();
