// What happens when the service stops in the middle of work, and whether backups can be used.
import fs from "node:fs";
import path from "node:path";
import { run, check, until, MINE, TEXT, OWNER } from "./harness.mjs";

await run("Restart", async (w) => {
  w.shards = 1; // a second shard has to wait 5 seconds at every start
  await w.start();
  const access = await w.login();
  const names = (prefix) => w.server.channels.filter((c) => c.name.startsWith(prefix)).map((c) => c.name).join();
  /** Starts a plan and kills the service during its n-th matching request. */
  const interrupt = async (changes, match, n, how, signal) => {
    const plan = (await w.tool(access, "preview_changes", { server_id: MINE, changes })).data;
    let seen = 0, reached;
    const at = new Promise((r) => (reached = r));
    w.hook = async (c) => { if (match(c) && ++seen === n) { setTimeout(reached, 50); return how; } };
    const pending = w.tool(access, "apply_changes", { plan_id: plan.plan_id }).catch(() => {});
    await at;
    await w.stop(signal);
    await pending;
    w.hook = null;
    return plan.plan_id;
  };
  const finished = async (id) => {
    let job;
    await until("the plan ends", async () => (job = (await w.tool(access, "get_job", { plan_id: id })).data).status !== "running", 20000);
    return job;
  };
  const create = (prefix) => [{ tool: "create_channels", arguments: { channels: [1, 2, 3, 4].map((n) => ({ name: `${prefix}-${n}`, kind: "text", ...(n === 1 && { ref: "first" }) })) } }, { tool: "send_message", arguments: { channel_id: "$first", content: prefix } }];
  const isCreate = (c) => c.method === "POST" && c.path.endsWith("/channels");
  const isMessage = (c) => c.method === "POST" && c.path.endsWith("/messages");

  // "silent": Discord did it, but we never heard. "drop": Discord never did it.
  let id = await interrupt(create("a"), isCreate, 3, "silent");
  await w.start();
  let job = await finished(id);
  check("a created channel is recognised after a crash, not created twice", job.status === "done" && names("a-") === "a-1,a-2,a-3,a-4", job);
  id = await interrupt(create("b"), isCreate, 3, "drop");
  await w.start();
  job = await finished(id);
  check("a channel that was not created yet is created after a crash", job.status === "done" && names("b-") === "b-1,b-2,b-3,b-4", job);
  id = await interrupt(create("c"), isMessage, 1, "silent");
  await w.start();
  job = await finished(id);
  check("a message is not posted twice", job.status === "done" && Object.values(w.messages).filter((m) => m.content === "c").length === 1, job);

  id = await interrupt([{ tool: "save_invite", arguments: { channel_id: TEXT } }], (c) => c.path.endsWith("/invites") && c.method === "POST", 1, "silent");
  await w.start();
  job = await finished(id);
  check("when it is unclear whether a step happened, the plan stops and says so", job.status === "failed" && job.error.includes("unclear"), job);

  id = await interrupt(create("d"), isCreate, 2, "drop");
  w.server.owner_id = "100000000000000002";
  await w.start();
  await until("the plan is given up", () => /shard online[^]*$/.test(w.log) && w.calls.at(-1), 1000).catch(() => {});
  await new Promise((r) => setTimeout(r, 1500));
  w.server.owner_id = OWNER;
  job = await finished(id);
  check("a plan does not continue for someone who lost access", job.status === "failed" && names("d-") === "d-1", job);

  // Stopped between "run it" and the check of whether it may still run.
  const isCheck = (c) => c.method === "GET" && c.path.endsWith("/channels");
  id = await interrupt(create("f"), isCheck, 1, "drop");
  w.server.channels.push({ ...w.channelNamed("general"), id: "500000000000000077", name: "f-0" });
  w.roleNamed("Mods").name = "Moderators";
  await w.start();
  job = await finished(id);
  check("a plan interrupted before its check is checked again", job.status === "done" && names("f-").includes("f-4"), job);
  id = await interrupt([{ tool: "update_channels", arguments: { channels: [{ channel_id: TEXT, name: "renamed" }] } }], isCheck, 1, "drop");
  w.channelNamed("general").topic = "x"; w.channelNamed("general").name = "changed";
  await w.start();
  job = await finished(id);
  check("and refused if the server changed", job.status === "failed" && job.error.includes("changed since") && names("changed"), job);

  // Message reading is off unless the person who runs the service wants it.
  const tools = async () => (await w.rpc(access, "tools/list")).json.result.tools.map((t) => t.name);
  await w.slash("messages", OWNER, "8", [{ name: "allow", value: true }]);
  check("with message reading switched on, an app can read", (await tools()).includes("read_messages") && !(await w.tool(access, "read_messages", { server_id: MINE, channel_id: TEXT })).error);
  await w.stop();
  w.reading = false;
  await w.start();
  const reads = () => w.calls.filter((c) => c.method === "GET" && /messages|reactions|polls/.test(c.path)).length, before = reads();
  check("without it, the tool is gone, also for older connections", !(await tools()).includes("read_messages") && (await tools()).includes("send_message"));
  check("calling it anyway reads nothing", (await w.tool(access, "read_messages", { server_id: MINE, channel_id: TEXT })).error && reads() === before);
  check("apps cannot ask for it", !(await (await fetch(w.base + "/.well-known/oauth-authorization-server")).text()).includes("messages:read") && !(await w.connect(await w.register())).page.includes("messages:read"));
  check("the slash command is gone", !w.last("PUT", "/commands").body.includes('"messages"') && (await w.slash("messages", OWNER, "8", [{ name: "allow", value: true }])).text === "Unknown command." && (await w.slash("status", OWNER, "8")).text.includes("cannot read messages"));
  check("and the privacy page says so", (await (await fetch(w.base + "/privacy")).text()).includes("never read or sent"));

  const file = fs.readdirSync(path.join(w.dir, "backups")).find((f) => /^guildwright-\d{4}-\d\d-\d\d\.db$/.test(f));
  check("a backup was written", !!file);
  await w.stop();
  for (const f of ["test.db", "test.db-wal", "test.db-shm"]) fs.rmSync(path.join(w.dir, f), { force: true });
  fs.rmSync(path.join(w.dir, "backups"), { recursive: true });
  await w.start();
  const fresh = await w.login();
  await w.grant("100000000000000003", "viewer");
  await w.stop();
  fs.rmSync(path.join(w.dir, "backups"), { recursive: true });
  await w.start();
  await until("a new backup", () => fs.existsSync(path.join(w.dir, "backups", file)));
  await w.stop();
  for (const f of ["test.db", "test.db-wal", "test.db-shm"]) fs.rmSync(path.join(w.dir, f), { force: true });
  fs.copyFileSync(path.join(w.dir, "backups", file), path.join(w.dir, "test.db"));
  await w.start();
  check("a restored backup keeps connections and access", (await w.tool(fresh, "list_servers")).data?.servers[0].id === MINE && (await w.slash("access", OWNER, "8")).text.includes("viewer"));

  if (process.platform !== "win32") {
    // Windows has no gentle stop signal for programs without a window.
    await w.stop();
    w.shards = 2;
    await w.start();
    const identified = w.identified.length;
    let release;
    w.hook = async (c) => { if (isCreate(c)) await new Promise((r) => (release = r)); };
    const plan = (await w.tool(fresh, "preview_changes", { server_id: MINE, changes: create("e") })).data;
    const pending = w.tool(fresh, "apply_changes", { plan_id: plan.plan_id }).catch(() => {});
    await until("the first step", () => release);
    const stopping = w.stop("SIGINT");
    setTimeout(() => { w.hook = null; release(); }, 300);
    await stopping; await pending;
    check("a normal stop finishes the current step only", names("e-") === "e-1");
    await w.start();
    check("a normal restart loads all servers again", w.identified.length === identified + 2 && !w.resumed.length);
    check("so the panel lists them", (await (await w.panel()).get()).html.includes("My &lt;b&gt;Server"));
    const e = await until("the rest", async () => (await w.tool(fresh, "get_job", { plan_id: plan.plan_id })).data.status === "done");
    check("and the plan is completed", names("e-") === "e-1,e-2,e-3,e-4");
  }
});
