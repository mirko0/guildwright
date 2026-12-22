// Gateway, login, tokens, scopes, slash command signatures and public pages.
import fs from "node:fs";
import path from "node:path";
import { run, check, until, OWNER, OTHER, MINE, THEIRS, EMPTY, TEXT } from "./harness.mjs";

await run("Login", async (w) => {
  await w.start();
  const { base } = w;
  check("two shards identify", w.identified.length === 2 && new Set(w.identified.map((i) => i.shard[0])).size === 2);
  check("only the GUILDS intent is used", w.identified.every((i) => i.intents === 1));
  check("bot appears online", w.identified.every((i) => i.presence.status === "online"));

  const anon = await w.rpc(null, "tools/list");
  check("no token is refused with a pointer to metadata", anon.status === 401 && anon.headers.get("www-authenticate").includes("resource_metadata="));
  check("made-up token is refused", (await w.rpc("nope", "tools/list")).status === 401);
  check("Discord's own token is refused", (await w.rpc("user-token", "tools/list")).status === 401);
  const meta = await (await fetch(base + "/.well-known/oauth-protected-resource/mcp")).json();
  check("resource matches the address users enter", meta.resource === base + "/mcp");
  const as = await (await fetch(base + "/.well-known/oauth-authorization-server")).json();
  check("issuer and PKCE are advertised", as.issuer === base && as.code_challenge_methods_supported[0] === "S256");
  check("all five scopes are advertised", as.scopes_supported.join() === "config:read,config:write,moderation:write,messages:write,messages:read");

  const client = await w.register();
  const manual = (extra) => fetch(w.authorizeUrl(client, extra), { redirect: "manual" });
  check("unregistered return address is not followed", (await manual({ redirect_uri: "https://evil.example/cb" })).status === 400);
  check("PKCE S256 is required", (await manual({ code_challenge_method: "plain" })).headers.get("location").includes("error=invalid_request"));
  check("tokens for other services are refused", (await manual({ resource: "https://other.example/mcp" })).headers.get("location").includes("error=invalid_target"));
  check("unknown scopes are refused", (await manual({ scope: "everything" })).headers.get("location").includes("error=invalid_scope"));

  const probe = await w.toServerPage(client);
  check("consent page escapes the app's name", probe.consentHtml.includes("Test &lt;script&gt;") && !probe.consentHtml.includes("<script>"));
  check("pages cannot be framed", probe.start.headers.get("x-frame-options") === "DENY");
  check("consent leads to Discord", probe.allow.headers.get("location").includes("/oauth2/authorize?"));
  check("another browser cannot finish the login", (await fetch(probe.callback, { headers: { cookie: "login=" + "a".repeat(43) } })).status === 400);
  const skipped = await fetch(w.authorizeUrl(client)), skippedHtml = await skipped.text(), cookie = skipped.headers.get("set-cookie").split(";")[0];
  check("Discord callback without consent is refused (confused deputy)", (await fetch(`${base}/oauth/discord/callback?state=${w.field(skippedHtml, "login")}&code=dc`, { headers: { cookie } })).status === 400);
  check("forged consent form is refused", (await fetch(base + "/oauth/consent", { method: "POST", redirect: "manual", headers: { cookie }, body: new URLSearchParams({ login: w.field(skippedHtml, "login"), csrf: "x", action: "allow" }) })).status === 400);

  const flow = await w.connect(client);
  check("only servers owned according to the bot are offered", flow.page.includes(MINE) && !flow.page.includes(THEIRS) && !flow.page.includes(EMPTY));
  check("Discord is not asked about servers without the bot", w.count("GET", `/guilds/${EMPTY}`) === 0);
  check("server names are escaped", !flow.page.includes("<b>Server"));
  check("reading messages is not ticked beforehand", flow.page.includes("value='messages:read'>") && flow.page.includes("value='config:write' checked>"));
  const back = new URL(flow.done.headers.get("location"));
  check("client gets code, state and issuer", back.searchParams.get("state") === "xyz" && back.searchParams.get("iss") === base && flow.code);
  check("Discord token is revoked after use", w.count("POST", "/oauth2/token/revoke") === 1);
  check("callback cannot be replayed", (await fetch(flow.callback, { headers: { cookie: flow.cookie } })).status === 400);

  check("wrong verifier is refused", (await w.redeem(client, flow.code, { code_verifier: "w".repeat(50) })).error === "invalid_grant");
  check("another client cannot use the code", (await w.redeem(await w.register(), flow.code)).error === "invalid_grant");
  const first = await w.redeem(client, flow.code);
  check("code gives tokens", first.status === 200 && first.token_type === "Bearer" && first.expires_in === 900);
  const second = await w.token({ grant_type: "refresh_token", client_id: client, refresh_token: first.refresh_token });
  check("refresh rotates tokens", second.status === 200 && second.refresh_token !== first.refresh_token);
  check("database holds no plain tokens", !["test.db", "test.db-wal"].some((f) => fs.existsSync(path.join(w.dir, f)) && fs.readFileSync(path.join(w.dir, f)).includes(second.access_token)));
  let access = second.access_token;

  const init = await w.rpc(access, "initialize", { protocolVersion: "2025-11-25", capabilities: {}, clientInfo: { name: "t", version: "1" } });
  check("initialize works for 2025-11-25", init.json?.result?.serverInfo?.name === "guildwright", init.text);
  const v = "2026-07-28", _meta = { "io.modelcontextprotocol/protocolVersion": v, "io.modelcontextprotocol/clientCapabilities": {}, "io.modelcontextprotocol/clientInfo": { name: "t", version: "1" } };
  const tools = (await w.rpc(access, "tools/list")).json.result.tools;
  const modern = await w.rpc(access, "tools/list", { _meta }, { "mcp-protocol-version": v, "mcp-method": "tools/list" });
  check("tools/list works for 2026-07-28", modern.json?.result?.tools?.length === tools.length, modern.text);
  console.log(`      ${tools.length} tools, ${JSON.stringify(tools).length} characters of descriptions`);
  check("every tool has a title and hints", tools.every((t) => t.annotations.title && "readOnlyHint" in t.annotations && t.inputSchema.type === "object"));
  check("foreign web origin is refused", (await w.rpc(access, "tools/list", {}, { origin: "https://evil.example" })).status === 403);
  const names = async (scopes) => (await w.rpc(await w.login(OWNER, scopes), "tools/list")).json.result.tools.map((t) => t.name);
  const [viewer, builder, nobody] = await Promise.all([names([]), names(["config:write"]), names(["moderation:write"])]);
  check("a connection that may only look sees no writing tools", viewer.includes("get_server_overview") && !viewer.some((n) => /create|update|delete|save|apply|send|ban|read_messages/.test(n)), viewer);
  check("tools follow the ticked permissions", builder.includes("create_channels") && !builder.includes("ban_members") && nobody.includes("ban_members") && !nobody.includes("create_channels") && nobody.includes("apply_changes"));
  const narrow = await w.redeem(client, (await w.connect(client, { scope: "config:read" })).code);
  check("ticking more than the app asked for has no effect", narrow.scope === "config:read");

  const list = await w.tool(access, "list_servers");
  check("list_servers shows the chosen server only", list.data.servers.length === 1 && list.data.servers[0].id === MINE && list.data.servers[0].your_access === "owner");

  // Servers arrive one by one after a shard connects. Until then, reads fall back to REST.
  const loads = () => w.count("GET", `/guilds/${MINE}/channels`), loading = Date.now();
  await until("server is cached", async () => { const n = loads(); await w.tool(access, "get_server_overview", { server_id: MINE }); return loads() === n; }, 60000);
  if (process.env.GUILDS) console.log(`      servers loaded within ${Date.now() - loading} ms of the first read`);
  w.server.channels[0].name = "renamed";
  w.event("CHANNEL_UPDATE", w.server.channels[0]);
  await until("the cache follows", async () => (await w.tool(access, "get_server_overview", { server_id: MINE })).text.includes("renamed"));
  check("the cache follows Gateway events", true);

  check("ping is answered", (await w.slash("ping")).json?.type === 1);
  const invites = [(await w.slash("invite", OTHER, "0")).json.data, (await w.slash("invite")).json.data];
  check("/invite gives anyone the link, also in a private chat", invites.every((d) => d.flags === 64 && d.components[0].components[0].url.includes("permissions=8866461766385655")), invites);
  const panels = [(await w.slash("panel", OTHER, "0")).json.data, (await w.slash("panel")).json.data];
  check("/panel gives anyone the panel's address, also in a private chat", panels.every((d) => d.flags === 64 && d.components[0].components[0].url === w.base + "/panel"), panels);
  check("/invite and /panel are registered next to /mcp", JSON.parse(w.last("PUT", "/commands").body).map((c) => c.name).join() === "mcp,invite,panel");
  check("changed request is refused", (await w.slash("pause", OWNER, "8", [], { tamper: true })).status === 401);
  check("old request is refused", (await w.slash("pause", OWNER, "8", [], { age: 600 })).status === 401);
  check("ordinary member is refused", (await w.slash("pause", OTHER, "1024")).text.includes("Only the server owner"));

  const [home, privacy] = await Promise.all(["/", "/privacy"].map(async (p) => (await fetch(base + p)).text()));
  check("home page shows the address", home.includes(base + "/mcp") && home.includes("permissions=8866461766385655"));
  check("privacy page has a contact", privacy.includes("help@example.com"));
  const metrics = await (await fetch(base + "/metrics")).text();
  check("metrics count shards and connections", metrics.includes("guildwright_shards_online 2") && /connections_active [1-9]/.test(metrics));
  check("metrics are hidden from the internet", (await fetch(base + "/metrics", { headers: { "x-forwarded-for": "1.2.3.4" } })).status === 404);

  check("reusing an old refresh token is refused", (await w.token({ grant_type: "refresh_token", client_id: client, refresh_token: first.refresh_token })).error === "invalid_grant");
  check("and it ends the whole connection", (await w.rpc(access, "tools/list")).status === 401);
  const twice = await w.connect(client), once = await w.redeem(client, twice.code);
  check("reusing a code ends its connection", (await w.redeem(client, twice.code)).error === "invalid_grant" && (await w.rpc(once.access_token, "tools/list")).status === 401);

  if (process.env.SHOW_MEMORY && process.platform === "win32") {
    const { execFileSync } = await import("node:child_process");
    console.log("Memory (MB, working set / private):", execFileSync("powershell", ["-NoProfile", "-Command", `$p=Get-Process -Id ${w.app.pid}; "{0:N1} / {1:N1}" -f ($p.WorkingSet64/1MB),($p.PrivateMemorySize64/1MB)`]).toString().trim());
  }
  access = await w.login();
  const alive = w.sockets.length;
  for (const s of w.sockets) s.socket.destroy();
  check("reads still work without the Gateway", !(await w.tool(access, "get_server_overview", { server_id: MINE })).error);
  await until("shards reconnect", () => w.sockets.length >= alive + 2 && w.sockets.at(-1).shard !== null);
  check("shards reconnect on their own", true);
  await until("shard 1 is back", () => w.sockets.some((s) => s.shard === 1 && !s.socket.destroyed));
  w.event("GUILD_CREATE", { id: MINE, name: "private-text", roles: "bad" });
  await until("bad event is reported", () => w.log.includes("unreadable event"));
  check("Discord data is not logged", !w.log.includes("private-text") && !w.log.includes(access));
});
