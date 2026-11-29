export const placeholder = "/шлях/до/mono intern/target/release/gate-server";

const shell = (s: string) =>
	/^[\w@%+=:,./-]+$/.test(s) ? s : `'${s.replaceAll("'", "'\\''")}'`;

/** The setup steps build the release binary, so a dev server's debug path is swapped for it. */
export function snippets(mcpCommand: string | null | undefined, test: boolean) {
	const bin =
		mcpCommand?.replace(/\/target\/debug\/(?=[^/]+$)/, "/target/release/") ??
		placeholder;
	const args = test ? ["mcp"] : ["mcp", "--live", "--upstream", "real"];
	return {
		bin,
		code: `claude mcp add taintgate -- ${shell(bin)} ${args.join(" ")}`,
		desktop: JSON.stringify(
			{ mcpServers: { taintgate: { command: bin, args } } },
			null,
			2,
		),
	};
}
