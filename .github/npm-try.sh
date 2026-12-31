#!/usr/bin/env bash
#   .github/npm-try.sh <version> <folder of packages>
set -euo pipefail

if [[ $# -ne 2 ]]; then
  echo "usage: $0 <version> <folder of packages>" >&2
  exit 2
fi
version="$1"
folder="$(cd "$2" && pwd)"

work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
cd "${work}"
system="$(node -p 'process.platform + "-" + process.arch')"
main="${folder}/aureliolo-steamship-${version}.tgz"
program="${folder}/aureliolo-steamship-${system}-${version}.tgz"
if command -v cygpath > /dev/null; then
  main="$(cygpath -m "${main}")"
  program="$(cygpath -m "${program}")"
fi

# speaks <command>...: the command, run as an MCP server, answers with its tools and nothing else.
speaks() {
  printf '%s\n' \
    '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"npm-try","version":"1"}}}' \
    '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
    '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
    | "$@" > answers
  node -e '
    const lines = require("node:fs").readFileSync("answers", "utf8").split("\n").filter(Boolean);
    const answers = new Map(lines.map((line) => JSON.parse(line)).map((a) => [a.id, a.result]));
    const names = (answers.get(2)?.tools ?? []).map((tool) => tool.name);
    const version = answers.get(1)?.serverInfo?.version;
    if (version !== process.argv[1] || !names.includes("check") || !names.includes("upload")) {
      console.error("The MCP server answered:\n" + lines.join("\n"));
      process.exit(1);
    }
  ' "${version}"
}

npm install --global --prefix "${work}/global" --cache "${work}/cache" --offline --no-audit \
  --no-fund "${main}" "${program}"
installed="${work}/global/bin/steamship"
if [[ "${system}" == win32-* ]]; then
  installed="${work}/global/steamship"
fi
said="$("${installed}" --version)"
test "${said}" = "steamship ${version}"
speaks "${installed}" mcp
if [[ "${system}" == win32-* ]]; then
  code=0
  status="$(STEAMSHIP_HOME="${work}/home" "${installed}" status)" || code=$?
  test "${code}" = 3
  grep -qF "console   Microsoft's ConPTY" <<< "${status}"
fi

speaks npx --yes --offline --cache "${work}/npx-cache" --package "${main}" --package "${program}" \
  -- steamship mcp
echo "The ${system} package of steamship ${version} runs, installed and through npx."
