// npm 으로 설치한 claude, codex 를 흉내 냄. 앱이 부르는 mcp 명령만 있고 CLAUDE_CONFIG_DIR, CODEX_HOME 의 설정을 고침
const fs = require("fs"), path = require("path");
const [tool, mcp, action, ...rest] = process.argv.slice(2);

function fail(why) {
  console.error(why);
  process.exit(1);
}
if (mcp !== "mcp") fail("모르는 명령: " + mcp);

if (tool === "claude") {
  const file = path.join(process.env.CLAUDE_CONFIG_DIR, ".claude.json");
  const config = JSON.parse(fs.readFileSync(file, "utf8"));
  const [scope, user, name, json] = rest;
  if (scope !== "--scope" || user !== "user") fail("범위가 없음");
  if (action === "add-json") config.mcpServers[name] = JSON.parse(json);
  else if (action === "remove" && config.mcpServers[name]) delete config.mcpServers[name];
  else fail("하지 못함: " + action);
  fs.writeFileSync(file, JSON.stringify(config, null, 2));
  process.exit(0);
}

const file = path.join(process.env.CODEX_HOME, "config.toml");
const text = fs.readFileSync(file, "utf8");
if (text.includes("broken")) fail("가짜 오류: 설정을 읽지 못함");
const servers = {};
let at;
for (const line of text.split(/\r?\n/)) {
  const head = line.match(/^\[mcp_servers\.([\w-]+)(\.env)?\]$/);
  const pair = line.match(/^(\w+) = (.*)$/);
  if (head) {
    servers[head[1]] ??= { env: {} };
    at = head[2] ? servers[head[1]].env : servers[head[1]];
  } else if (pair) at[pair[1]] = pair[2].startsWith("'") ? pair[2].slice(1, -1) : JSON.parse(pair[2]);
}
const name = rest.shift();
if (action !== "add" && !servers[name]) fail(`Error: No MCP server named '${name}' found.`);
if (action === "get") {
  console.log(JSON.stringify({ name, transport: { type: "stdio", ...servers[name] } }));
  process.exit(0);
}
delete servers[name];
if (action === "add") {
  const env = {};
  while (rest[0] === "--env") {
    const [, key, value] = rest.splice(0, 2)[1].match(/^(\w+)=(.*)$/);
    env[key] = value;
  }
  if (rest.shift() !== "--") fail("명령이 없음");
  servers[name] = { command: rest[0], args: rest.slice(1), env };
}
const pairs = (o) => Object.entries(o).filter(([k]) => k !== "env").map(([k, v]) => `${k} = ${JSON.stringify(v)}\n`).join("");
fs.writeFileSync(file, Object.entries(servers).map(([n, s]) => `[mcp_servers.${n}]\n${pairs(s)}[mcp_servers.${n}.env]\n${pairs(s.env)}`).join(""));
