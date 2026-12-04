import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
	computeSqlChecksum,
	createMigrationFile,
	getMigrationStatus,
	loadMigrationFiles,
	runMigrations,
} from "../src/db/migrator.js";

function createFakePgPool({ failOnSubstring = null } = {}) {
	const appliedRows = new Map();
	const executedSql = [];
	let lockCount = 0;

	const client = {
		released: false,
		async query(sql, params = []) {
			const normalized = String(sql).trim();
			executedSql.push(normalized);

			if (normalized.startsWith("SELECT pg_advisory_lock")) {
				lockCount++;
				return { rows: [] };
			}
			if (normalized.startsWith("SELECT pg_advisory_unlock")) {
				lockCount--;
				return { rows: [] };
			}
			if (normalized.startsWith("CREATE TABLE IF NOT EXISTS schema_migrations")) {
				return { rows: [] };
			}
			if (normalized.startsWith("SELECT version, checksum FROM schema_migrations")) {
				return {
					rows: Array.from(appliedRows.values()).sort((a, b) =>
						a.version.localeCompare(b.version),
					),
				};
			}
			if (normalized.startsWith("SELECT version, checksum, applied_at FROM schema_migrations")) {
				return {
					rows: Array.from(appliedRows.values()).sort((a, b) =>
						a.version.localeCompare(b.version),
					),
				};
			}
			if (normalized === "BEGIN" || normalized === "COMMIT" || normalized === "ROLLBACK") {
				return { rows: [] };
			}
			if (normalized.startsWith("INSERT INTO schema_migrations")) {
				appliedRows.set(params[0], {
					version: params[0],
					checksum: params[1],
					applied_at: new Date().toISOString(),
				});
				return { rows: [] };
			}
			if (failOnSubstring && normalized.includes(failOnSubstring)) {
				throw new Error("Simulated SQL failure");
			}
			return { rows: [] };
		},
		release() {
			this.released = true;
		},
	};

	return {
		async connect() {
			return client;
		},
		client,
		appliedRows,
		executedSql,
		getLockCount: () => lockCount,
	};
}

test("computeSqlChecksum normalizes CRLF and LF identically", () => {
	const lf = "CREATE TABLE a (\n  id INT\n);\n";
	const crlf = "CREATE TABLE a (\r\n  id INT\r\n);\r\n";
	assert.equal(computeSqlChecksum(lf), computeSqlChecksum(crlf));
});

test("bundled migrations load in ascending order", () => {
	const files = loadMigrationFiles();
	assert.ok(files.length >= 2);
	assert.equal(files[0].version, "0001_initial_tables");
	assert.equal(files[1].version, "0002_legacy_column_sync");
});

test("runMigrations applies pending files once, skips on rerun, and checks checksums", async () => {
	const dir = mkdtempSync(join(tmpdir(), "wispr-mig-"));
	try {
		writeFileSync(join(dir, "0001_init.sql"), "CREATE TABLE t1 (id INT);\n");
		writeFileSync(join(dir, "0002_idx.sql"), "CREATE INDEX idx_t1 ON t1(id);\n");

		const pool = createFakePgPool();
		const first = await runMigrations(pool, { migrationsDir: dir });
		assert.deepEqual(first.applied, ["0001_init", "0002_idx"]);
		assert.deepEqual(first.skipped, []);
		assert.equal(pool.getLockCount(), 0);
		assert.equal(pool.client.released, true);

		const second = await runMigrations(pool, { migrationsDir: dir });
		assert.deepEqual(second.applied, []);
		assert.deepEqual(second.skipped, ["0001_init", "0002_idx"]);

		const status = await getMigrationStatus(pool, { migrationsDir: dir });
		assert.equal(status.length, 2);
		assert.equal(status[0].applied, true);
		assert.equal(status[0].checksumValid, true);

		writeFileSync(join(dir, "0001_init.sql"), "CREATE TABLE t1_modified (id INT);\n");
		await assert.rejects(
			() => runMigrations(pool, { migrationsDir: dir }),
			/Checksum mismatch/,
		);
	} finally {
		rmSync(dir, { recursive: true, force: true });
	}
});

test("runMigrations rolls back transaction when SQL throws and releases lock", async () => {
	const dir = mkdtempSync(join(tmpdir(), "wispr-mig-fail-"));
	try {
		writeFileSync(join(dir, "0001_ok.sql"), "CREATE TABLE t1 (id INT);\n");
		writeFileSync(join(dir, "0002_broken.sql"), "BROKEN STATEMENT;\n");

		const pool = createFakePgPool({ failOnSubstring: "BROKEN STATEMENT" });
		await assert.rejects(
			() => runMigrations(pool, { migrationsDir: dir }),
			/Migration "0002_broken" failed/,
		);
		assert.ok(pool.executedSql.includes("ROLLBACK"));
		assert.equal(pool.appliedRows.has("0001_ok"), true);
		assert.equal(pool.appliedRows.has("0002_broken"), false);
		assert.equal(pool.getLockCount(), 0);
	} finally {
		rmSync(dir, { recursive: true, force: true });
	}
});

test("createMigrationFile generates incrementing sequence numbers", () => {
	const dir = mkdtempSync(join(tmpdir(), "wispr-mig-create-"));
	try {
		const f1 = createMigrationFile("add_users", { migrationsDir: dir });
		const f2 = createMigrationFile("add_indexes", { migrationsDir: dir });
		assert.equal(f1.filename, "0001_add_users.sql");
		assert.equal(f2.filename, "0002_add_indexes.sql");
	} finally {
		rmSync(dir, { recursive: true, force: true });
	}
});
