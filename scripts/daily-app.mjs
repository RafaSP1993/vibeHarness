// The daily use of the installed demo: projects, instructions, quotes, models, messages that wait and copies.
// Usage: node daily-app.mjs <step> <folder of the main browser> <data folder of the app> <file>
// The file keeps what there was, to compare it after the app closes.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";

import { caller, connect, invoke, newId, openKeys, until } from "./webview.mjs";

const [step, browser, data, file] = process.argv.slice(2);

const page = await connect(browser);
await until("the start screen", () =>
  page.evaluate(`document.body.innerText.includes('Todo funciona')`),
);
const call = caller(page);

/** Everything that the user can see. */
async function everything() {
  const projects = await call("projects_list");
  const all = [];
  for (const { id, name } of projects) {
    const { version, body } = await call("instructions_get", { projectId: id });
    const { items } = await call("instances_list", { projectId: id });
    const conversations = [];
    for (const { id: instanceId, title, model_id } of items) {
      const { items: messages } = await call("messages_list", { instanceId });
      const waiting = await call("queue_list", { instanceId });
      conversations.push({ instanceId, title, model_id, messages, waiting });
    }
    all.push({ id, name, version, body, conversations });
  }
  return all;
}

/** Sends a message and returns the text of the reply. */
async function ask(instanceId, text, more = {}) {
  const before = (await call("messages_list", { instanceId })).items.length;
  await call("messages_send", { id: newId(), instanceId, text, ...more });
  const reply = await until(`the reply to "${text}"`, async () => {
    const { items } = await call("messages_list", { instanceId });
    const last = items.at(-1);
    return (
      items.length === before + 2 && last.turn_status === "completed" && last
    );
  });
  return textOf(reply);
}
const textOf = ({ parts }) =>
  parts
    .filter((part) => part.kind === "text")
    .map((part) => part.text)
    .join("");

const save = (value) => writeFileSync(file, JSON.stringify(value));
const saved = () => JSON.parse(readFileSync(file, "utf8"));
const newest = (copies, kind) =>
  copies.filter((copy) => copy.kind === kind).sort((a, b) => b.at - a.at)[0];

const steps = {
  projects: async () => {
    const [work, home] = [newId(), newId()];
    await call("projects_create", { id: work, name: "Trabajo" });
    const [large, medium] = await call("models_list", { projectId: work });
    await call("projects_create", { id: home, name: "Casa" });
    const instructions = { projectId: work, version: 0, body: "Sé breve" };
    await call("instructions_save", instructions);
    const create = (projectId) =>
      call("instances_create", { id: newId(), projectId, modelId: large.id });
    const [{ id }, { id: other }] = [await create(work), await create(home)];

    const [first, apart] = await Promise.all([
      ask(id, "Hola"),
      ask(other, "Hola"),
    ]);
    assert.match(first, /mistral-large.*\n*Sé breve/s);
    // The instructions of a project never reach another one.
    assert.match(apart, /El proyecto no tiene instrucciones/);

    await call("instructions_save", {
      ...instructions,
      version: 1,
      body: "Sé amable",
    });
    const { items } = await call("messages_list", { instanceId: id });
    const quote = { message_id: items[1].id, start: 0, end: 25 };
    const more = { modelId: medium.id, quotes: [quote] };
    const second = await ask(id, "Explica esto", more);
    assert.match(second, /mistral-medium/);
    assert.match(second, /Sé amable/);
    assert.doesNotMatch(second, /Sé breve/);
    const [quoted] = (await call("messages_list", { instanceId: id })).items[2]
      .parts;
    assert.equal(quoted.kind, "quote");
    assert.ok(
      second.includes(quoted.text),
      `${quoted.text} is not in ${second}`,
    );
  },
  // The caller of this script kills the app after this step.
  "messages that wait": async () => {
    const work = (await call("projects_list")).find(
      (one) => one.name === "Trabajo",
    );
    const [{ id: instanceId }] = (
      await call("instances_list", { projectId: work.id })
    ).items;
    for (const text of ["palabra ".repeat(300), "uno", "dos", "tres"]) {
      await call("messages_send", { id: newId(), instanceId, text });
    }
    const waiting = await call("queue_list", { instanceId });
    assert.deepEqual(
      waiting.map((one) => one.text),
      ["uno", "dos", "tres"],
    );
    save({ instanceId, waiting: waiting.map((one) => one.id) });
  },
  "held messages": async () => {
    const { instanceId, waiting } = saved();
    const held = await call("queue_list", { instanceId });
    assert.deepEqual(
      held.map((one) => one.id),
      waiting,
    );
    assert.ok(held.every((one) => one.held));
    const before = (await call("messages_list", { instanceId })).items;
    assert.equal(before.at(-1).turn_status, "interrupted");
    await call("queue_remove", { id: waiting[1] });
    await call("queue_send_now", { id: waiting[2] });
    const items = await until("the two replies", async () => {
      const { items } = await call("messages_list", { instanceId });
      const last = items.at(-1);
      const done =
        items.length === before.length + 4 && last.turn_status === "completed";
      // If it takes too long, this says how far it came.
      const found = items.map((one) => `${one.author} ${one.turn_status}`);
      assert.ok(done, found.slice(before.length).join(", "));
      return items;
    });
    const sent = items
      .slice(before.length)
      .filter((one) => one.author === "user");
    assert.deepEqual(sent.map(textOf), ["tres", "uno"]);
  },
  copy: async () => {
    const guarded = await openKeys(page, data);
    assert.equal(await guarded.evaluate(invoke("backups_create")), "ok");
    guarded.close();
    save(await everything());
    const [{ id: projectId }] = await call("projects_list");
    const [{ id: modelId }] = await call("models_list", { projectId });
    const { id } = await call("instances_create", {
      id: newId(),
      projectId,
      modelId,
    });
    await ask(id, "Después de la copia");
    await call("projects_create", { id: newId(), name: "Después" });
    assert.notDeepEqual(await everything(), saved());
  },
  // The window of the question stays open, and the caller of this script answers.
  "asking to restore": async () => {
    const guarded = await openKeys(page, data);
    const { copies } = await caller(guarded)("backups_get");
    const { name } = newest(copies, "manual");
    const input = { name, recovery: null };
    await guarded.evaluate(
      `{ ${invoke("backups_restore", input)}; undefined }`,
    );
    guarded.close();
  },
  "what there was": async () => {
    assert.deepEqual(await everything(), saved());
    const guarded = await openKeys(page, data);
    const { copies } = await caller(guarded)("backups_get");
    assert.ok(newest(copies, "before_restore"), "nothing to go back to");
    guarded.close();
  },
};

await steps[step]();
page.close();
console.log(`ok: ${step}`);
