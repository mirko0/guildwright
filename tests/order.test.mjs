// Arranging roles: what the bot cannot move is reported, and the rest of the plan still happens.
import { run, check, MINE, TEXT, OWNER, MOD, MOD_ROLE, LOW_ROLE, BOT_ROLE, BOSS_ROLE } from "./harness.mjs";

await run("Role order", async (w) => {
  await w.start();
  const access = await w.login();
  const place = async (positions) => {
    for (const [id, position] of Object.entries(positions)) { w.roleById(id).position = position; w.event("GUILD_ROLE_UPDATE", { guild_id: MINE, role: w.roleById(id) }); }
    await new Promise((r) => setTimeout(r, 200));
  };
  const at = (id) => w.roleById(id).position;
  const order = (...ids) => ({ tool: "update_roles", arguments: { order: ids } });
  const topic = (text) => ({ tool: "update_channels", arguments: { channels: [{ channel_id: TEXT, topic: text }] } });
  const preview = async (...changes) => (await w.tool(access, "preview_changes", { server_id: MINE, changes })).data;
  const apply = async (plan) => (await w.tool(access, "apply_changes", { plan_id: plan.plan_id })).data;
  const moves = () => w.calls.filter((c) => c.method === "PATCH" && c.path.endsWith("/roles")).length;
  const hasTopic = (text) => w.server.channels.find((c) => c.id === TEXT).topic === text;

  let plan = await preview(order(BOT_ROLE, LOW_ROLE, MOD_ROLE), topic("one"));
  check("the bot's own role may be named where it already is", !plan.changes.some((c) => c.will_be_skipped_because), plan);
  let job = await apply(plan);
  check("and the roles below it are arranged", job.status === "done" && job.done === "2 of 2" && at(LOW_ROLE) > at(MOD_ROLE) && at(BOT_ROLE) === 8, job);

  await place({ [LOW_ROLE]: 1, [MOD_ROLE]: 3 });
  plan = await preview(order(LOW_ROLE, BOSS_ROLE, MOD_ROLE, BOT_ROLE), topic("two"));
  const skipped = plan.changes.filter((c) => c.will_be_skipped_because).map((c) => c.change);
  check("the preview flags the bot's role and the one above it", skipped.length === 2 && skipped[0].includes("Boss") && skipped[1].includes("Bot"), plan);
  job = await apply(plan);
  check("the other roles are arranged and the plan goes on", job.status === "done" && job.done === "2 of 4" && at(LOW_ROLE) > at(MOD_ROLE) && at(BOSS_ROLE) === 9 && at(BOT_ROLE) === 8 && hasTopic("two"), job);
  check("the answer says what was left out", job.results.filter((r) => r.not_done).length === 2 && job.next.includes("left out"), job);

  // Discord gives new roles position 1, so in many servers all roles share it.
  w.nextId = 730000000000000001n; // newer than the roles that exist, as in Discord
  await place({ [BOT_ROLE]: 1, [MOD_ROLE]: 1, [LOW_ROLE]: 1 });
  let before = moves();
  plan = await preview({ tool: "create_roles", arguments: { roles: [{ ref: "dev", name: "Developer", permissions: ["KICK_MEMBERS"] }] } }, order("$dev", LOW_ROLE), topic("three"));
  check("roles that share the bot's position are flagged", plan.status === "needs_approval" && plan.changes[1].will_be_skipped_because?.includes("same position"), plan);
  const page = await w.decide(plan.approval_url);
  job = (await w.tool(access, "get_job", { plan_id: plan.plan_id })).data;
  check("the plan goes on without arranging them", job.status === "done" && job.done === "2 of 3" && w.roleNamed("Developer") && hasTopic("three") && moves() === before, job);
  check("the approval page says so too", page.html.includes("Some changes were left out") && page.html.includes("2 of 3") && page.html.includes("same position"), page.html);
  const alone = await w.tool(access, "update_roles", { server_id: MINE, order: [LOW_ROLE, MOD_ROLE] });
  check("with nothing else to do, the reason is the answer", alone.error && alone.text.includes("same position") && moves() === before, alone.text);

  // Low and Developer share position 1 with Mods, which is older, thus higher, and not listed.
  const dev = w.roleNamed("Developer").id;
  await place({ [BOT_ROLE]: 8, [MOD_ROLE]: 1, [LOW_ROLE]: 1, [dev]: 1 });
  job = await apply(await preview(order(dev, LOW_ROLE)));
  check("an unlisted role at the same position stays above", job.status === "done" && at(MOD_ROLE) > at(dev) && at(dev) > at(LOW_ROLE), job);

  await place({ [MOD_ROLE]: 1, [LOW_ROLE]: 1, [dev]: 1 });
  before = moves();
  await w.slash("grant", OWNER, "8", [{ name: "user", value: MOD }, { name: "level", value: "full" }]);
  const lifted = await w.tool(await w.login(MOD), "update_roles", { server_id: MINE, order: [dev, LOW_ROLE] });
  check("nobody can lift roles over their own that way", lifted.error && lifted.text.includes("same position") && moves() === before, lifted.text);

  const refuse = (c) => (c.method === "PATCH" && c.path.endsWith("/roles") ? { status: 400, body: { message: "Missing Permissions", code: 50013 } } : undefined);
  plan = await preview(order(dev, LOW_ROLE), topic("four"));
  w.hook = refuse;
  job = await apply(plan);
  check("if Discord refuses the order, the plan goes on and says so", job.status === "done" && job.done === "1 of 2" && job.results[0].not_done.includes("Missing Permissions") && hasTopic("four"), job);
  plan = await preview(topic("five"), { tool: "update_roles", arguments: { roles: [{ role_id: LOW_ROLE, name: "Renamed" }] } });
  w.hook = (c) => (c.method === "PATCH" && c.path.endsWith(TEXT) ? { status: 403, body: { message: "Missing Permissions", code: 50013 } } : undefined);
  job = await apply(plan);
  check("any other refusal still stops the plan", job.status === "failed" && w.roleById(LOW_ROLE).name === "Low", job);
  w.hook = null;
});
