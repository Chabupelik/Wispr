import { getSettings } from "../core/config.js";
import { createDbPool, waitForDatabase } from "./database.js";
import { createMigrationFile, getMigrationStatus, runMigrations } from "./migrator.js";

async function main() {
	const [command = "up", arg] = process.argv.slice(2);

	if (command === "create") {
		const created = createMigrationFile(arg);
		console.log(`[MIGRATOR] Created ${created.path}`);
		return;
	}

	const settings = getSettings();
	if (!settings.databaseUrl) {
		throw new Error("DATABASE_URL is not set");
	}

	const pool = createDbPool(settings.databaseUrl);
	try {
		await waitForDatabase(pool);
		if (command === "status") {
			const list = await getMigrationStatus(pool);
			for (const item of list) {
				const state = item.applied
					? item.checksumValid
						? "applied"
						: "checksum-mismatch"
					: "pending";
				console.log(`${item.version} [${state}]`);
			}
			return;
		}
		if (command === "up") {
			const { applied, skipped } = await runMigrations(pool);
			console.log(
				`[MIGRATOR] Applied: ${applied.length} (${applied.join(", ") || "none"}), skipped: ${skipped.length}`,
			);
			return;
		}
		throw new Error(`Unknown command "${command}". Expected: up | status | create <name>`);
	} finally {
		await pool.end();
	}
}

main().catch((err) => {
	console.error("[MIGRATOR ERROR]", err.message);
	process.exit(1);
});
