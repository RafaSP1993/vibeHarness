// The daily use of the installed demo: projects, instructions, quotes, models, messages that wait and copies.
// Usage: node daily-app.mjs <step> <folder of the main browser> <data folder of the app> <file>
// The file keeps what there was, to compare it after the app closes.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";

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

/** Without what only one of the versions shows. */
const whatWasWritten = (all) =>
  all.map(({ id, name, version, body, conversations }) => ({
    ...{ id, name, version, body },
    conversations: conversations.map((one) => ({
      ...{ id: one.instanceId, title: one.title, model: one.model_id },
      messages: one.messages.map(({ id, author, turn_status, parts }) => ({
        ...{ id, author, turn_status, parts },
      })),
    })),
  }));

/** Sends a message and returns the text of the reply. */
async function ask(instanceId, text, more = {}) {
  const before = (await call("messages_list", { instanceId })).items.length;
  await call("messages_send", { id: newId(), instanceId, text, ...more });
  const reply = await until(`the reply to "${text}"`, async () => {
    const { items } = await call("messages_list", { instanceId });
    const last = items.at(-1);
    // Each call that fails is also in the list.
    return (
      items.length >= before + 2 && last.turn_status === "completed" && last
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

/** Answers like Ollama, and keeps what reaches it. */
async function localServer(name) {
  const received = [];
  const details = {
    capabilities: ["completion"],
    model_info: {
      "general.architecture": "test",
      "test.context_length": 131072,
    },
  };
  const reply =
    `${JSON.stringify({ message: { role: "assistant", content: "Soy el local" }, done: false })}\n` +
    `${JSON.stringify({ message: { role: "assistant", content: "" }, done: true, done_reason: "stop" })}\n`;
  const server = createServer(async (request, response) => {
    let body = "";
    for await (const part of request) body += part;
    if (request.url === "/api/tags") {
      response.end(JSON.stringify({ models: [{ name }] }));
    } else if (request.url === "/api/show") {
      response.end(JSON.stringify(details));
    } else {
      received.push(JSON.parse(body));
      response.end(reply);
    }
  });
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(11434, "127.0.0.1", resolve);
  });
  const close = () => {
    server.close();
    server.closeAllConnections();
  };
  return { received, close };
}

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
  // With the earlier version of the app.
  "before the update": async () => save(whatWasWritten(await everything())),
  "after the update": async () => {
    const all = await everything();
    assert.deepEqual(whatWasWritten(all), saved());
    // The providers that came with the update receive nothing until the user says it.
    const guarded = await openKeys(page, data);
    const protectedCall = caller(guarded);
    for (const { id: projectId } of all) {
      const found = await protectedCall("project_providers_get", { projectId });
      assert.deepEqual([found.allowed, found.fallback], [["mistral"], null]);
    }
    assert.deepEqual(await protectedCall("default_providers_get"), ["mistral"]);
    guarded.close();
    const [{ instanceId, messages }] = all.find(
      (one) => one.name === "Trabajo",
    ).conversations;
    const replies = messages.filter((one) => one.author !== "user").length;
    const reply = await ask(instanceId, "Después de actualizar");
    assert.ok(reply.includes(`Respuestas mías: ${replies} `), reply);
  },
  "the five providers": async () => {
    const local = await localServer("prueba:1b");
    const guarded = await openKeys(page, data);
    const protectedCall = caller(guarded);
    const projectId = newId();
    await call("projects_create", { id: projectId, name: "Proveedores" });
    const allow = async (allowed, fallback = null) => {
      const { version } = await protectedCall("project_providers_get", {
        projectId,
      });
      const input = { projectId, version, allowed, fallback };
      await protectedCall("project_providers_save", input);
    };
    const instructions = (version, body) =>
      call("instructions_save", { projectId, version, body });
    const add = { name: "prueba:1b", context: 16384 };
    await protectedCall("local_models_save", add);

    const model = async (provider) => {
      const models = await call("models_list", { projectId });
      return models.find((one) => one.provider === provider);
    };
    const all = ["mistral", "anthropic", "openai", "gemini", "ollama"];
    for (const provider of all.slice(1)) {
      assert.equal((await model(provider)).state, "not_allowed");
    }
    await allow(all);
    const ids = {};
    for (const provider of all) {
      const { id, state } = await model(provider);
      assert.equal(state, "ready", provider);
      ids[provider] = id;
    }

    await instructions(0, "Sé breve");
    const { id } = await call("instances_create", {
      id: newId(),
      projectId,
      modelId: ids.mistral,
    });
    const received = (questions, own, older, others) =>
      `Mensajes tuyos: ${questions}. Respuestas mías: ${own} ` +
      `(con otras instrucciones: ${older}). De otros modelos: ${others}.`;
    const says = async (provider, text, ...parts) => {
      const reply = await ask(id, text, { modelId: ids[provider] });
      for (const part of parts) {
        assert.ok(
          reply.includes(part),
          `${provider}: "${part}" is not in ${reply}`,
        );
      }
    };
    await says("mistral", "Uno", "`mistral-", received(1, 0, 0, 0));
    await says("anthropic", "Dos", "`claude-", received(2, 0, 0, 1));
    await says("openai", "Tres", "`gpt-", received(3, 0, 0, 2));
    await instructions(1, "Sé amable");
    await says(
      "gemini",
      "Cuatro",
      "`gemini-",
      "Sé amable",
      received(4, 0, 0, 3),
    );
    await says("ollama", "Cinco", "Soy el local");
    const [{ model: name, messages }] = local.received;
    assert.equal(name, "prueba:1b");
    assert.match(messages[0].content, /Sé amable/);
    const roles = messages.map((one) => one.role).join(" ");
    assert.equal(roles, `system${" user assistant".repeat(4)} user`);
    // Back to the first one, which wrote its reply with the old instructions.
    await says("mistral", "Seis", "Sé amable", received(6, 1, 1, 4));

    // The first one is down.
    await allow(all, ids.anthropic);
    await says("mistral", "Está caído", "`claude-", received(7, 1, 1, 5));
    const last = async () =>
      (await call("messages_list", { instanceId: id })).items.at(-1);
    const { call: replaced } = await last();
    assert.ok(replaced.instead_of, "it does not say who should have answered");
    assert.notEqual(replaced.instead_of, replaced.model);

    await allow(["mistral"]);
    const before = (await last()).id;
    for (const provider of all.slice(1)) {
      const input = {
        id: newId(),
        instanceId: id,
        text: "No llega",
        modelId: ids[provider],
      };
      const answer = await page.evaluate(invoke("messages_send", input));
      assert.match(answer, /provider_not_allowed/, provider);
    }
    assert.equal((await last()).id, before);
    assert.equal(local.received.length, 1, "the local model received more");
    await says("mistral", "Siete", "`mistral-", received(8, 2, 1, 5));
    guarded.close();
    local.close();
  },
};

await steps[step]();
page.close();
console.log(`ok: ${step}`);
