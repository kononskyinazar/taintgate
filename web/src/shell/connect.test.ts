import { describe, expect, it } from "vitest";
import { placeholder, snippets } from "./connect";

const debug = "/Users/a b/mono intern/target/debug/gate-server";
const release = "/Users/a b/mono intern/target/release/gate-server";

describe("snippets", () => {
	it("points a debug server at the release binary, quoted for the shell", () => {
		const s = snippets(debug, false);
		expect(s.bin).toBe(release);
		expect(s.code).toBe(
			`claude mcp add taintgate -- '${release}' mcp --live --upstream real`,
		);
		expect(JSON.parse(s.desktop)).toEqual({
			mcpServers: {
				taintgate: {
					command: release,
					args: ["mcp", "--live", "--upstream", "real"],
				},
			},
		});
	});

	it("leaves a plain path unquoted and drops the live flags for the test shop", () => {
		const s = snippets("/opt/tg/target/release/gate-server", true);
		expect(s.code).toBe(
			"claude mcp add taintgate -- /opt/tg/target/release/gate-server mcp",
		);
		expect(JSON.parse(s.desktop).mcpServers.taintgate.args).toEqual(["mcp"]);
	});

	it("escapes a single quote inside the path", () => {
		expect(snippets("/x/it's/gate-server", true).code).toBe(
			"claude mcp add taintgate -- '/x/it'\\''s/gate-server' mcp",
		);
	});

	it("falls back to the placeholder without a known binary", () => {
		const s = snippets(undefined, true);
		expect(s.bin).toBe(placeholder);
		expect(s.code).toBe(`claude mcp add taintgate -- '${placeholder}' mcp`);
	});
});
