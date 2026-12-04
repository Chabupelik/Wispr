import crypto from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const DEFAULT_MIGRATIONS_DIR = resolve(
	fileURLToPath(new URL(".", import.meta.url)),
	"../../migrations/versions",
);

const MIGRATION_LOCK_KEY = 73920145;

export function computeSqlChecksum(sqlText) {
	const normalized = sqlText.replace(/\r\n/g, "\n");
	return crypto.createHash("sha256").update(normalized, "utf8").digest("hex");
}

export function loadMigrationFiles(migrationsDir = DEFAULT_MIGRATIONS_DIR) {
	if (!existsSync(migrationsDir)) {
		return [];
	}

	const entries = readdirSync(migrationsDir, { withFileTypes: true })
		.filter((entry) => entry.isFile() && entry.name.endsWith(".sql"))
		.map((entry) => entry.name)
		.sort((a, b) => a.localeCompare(b));

	return entries.map((filename) => {
		const fullPath = join(migrationsDir, filename);
		const sql = readFileSync(fullPath, "utf8");
		const version = filename.replace(/\.sql$/i, "");
		return {
			version,
			filename,
			path: fullPath,
			sql,
			checksum: computeSqlChecksum(sql),
			noTransaction: /^\s*--\s*no-transaction\b/im.test(sql),
		};
	});
}

async function ensureMigrationsTable(client) {
	await client.query(`
		CREATE TABLE IF NOT EXISTS schema_migrations (
			version VARCHAR(255) PRIMARY KEY,
			checksum VARCHAR(64) NOT NULL,
			applied_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT CURRENT_TIMESTAMP
		)
	`);
}

/**
 * Applies pending SQL migrations in deterministic order with advisory locking.
 */
export async function runMigrations(
	pool,
	{ migrationsDir = DEFAULT_MIGRATIONS_DIR, verifyChecksums = true, useAdvisoryLock = true } = {},
) {
	const migrations = loadMigrationFiles(migrationsDir);
	const client = await pool.connect();
	const applied = [];
	const skipped = [];

	try {
		if (useAdvisoryLock) {
			await client.query("SELECT pg_advisory_lock($1)", [MIGRATION_LOCK_KEY]);
		}

		await ensureMigrationsTable(client);
		const existingRes = await client.query(
			"SELECT version, checksum FROM schema_migrations ORDER BY version ASC",
		);
		const existingMap = new Map(
			existingRes.rows.map((r) => [r.version, r.checksum]),
		);

		for (const migration of migrations) {
			const recordedChecksum = existingMap.get(migration.version);
			if (recordedChecksum !== undefined) {
				if (verifyChecksums && recordedChecksum !== migration.checksum) {
					throw new Error(
						`Checksum mismatch for already-applied migration "${migration.version}"`,
					);
				}
				skipped.push(migration.version);
				continue;
			}

			if (!migration.noTransaction) {
				await client.query("BEGIN");
			}
			try {
				if (migration.sql.trim().length > 0) {
					await client.query(migration.sql);
				}
				await client.query(
					"INSERT INTO schema_migrations (version, checksum) VALUES ($1, $2)",
					[migration.version, migration.checksum],
				);
				if (!migration.noTransaction) {
					await client.query("COMMIT");
				}
				applied.push(migration.version);
			} catch (err) {
				if (!migration.noTransaction) {
					await client.query("ROLLBACK").catch(() => {});
				}
				throw new Error(
					`Migration "${migration.version}" failed: ${err.message}`,
					{ cause: err },
				);
			}
		}

		return { applied, skipped };
	} finally {
		if (useAdvisoryLock) {
			await client
				.query("SELECT pg_advisory_unlock($1)", [MIGRATION_LOCK_KEY])
				.catch(() => {});
		}
		client.release();
	}
}

/**
 * Reports applied and pending migrations without mutating database state.
 */
export async function getMigrationStatus(
	pool,
	{ migrationsDir = DEFAULT_MIGRATIONS_DIR } = {},
) {
	const migrations = loadMigrationFiles(migrationsDir);
	const client = await pool.connect();
	try {
		await ensureMigrationsTable(client);
		const res = await client.query(
			"SELECT version, checksum, applied_at FROM schema_migrations ORDER BY version ASC",
		);
		const existingMap = new Map(res.rows.map((r) => [r.version, r]));

		return migrations.map((m) => {
			const row = existingMap.get(m.version);
			return {
				version: m.version,
				filename: m.filename,
				applied: Boolean(row),
				appliedAt: row ? row.applied_at : null,
				checksumValid: row ? row.checksum === m.checksum : null,
			};
		});
	} finally {
		client.release();
	}
}

/**
 * Creates a timestamp/sequence-numbered SQL migration file.
 */
export function createMigrationFile(
	slug,
	{ migrationsDir = DEFAULT_MIGRATIONS_DIR } = {},
) {
	if (!slug || !/^[a-zA-Z0-9_-]+$/.test(slug)) {
		throw new Error("Migration name must match /^[a-zA-Z0-9_-]+$/");
	}
	mkdirSync(migrationsDir, { recursive: true });
	const existing = loadMigrationFiles(migrationsDir);
	const maxSeq = existing.reduce((max, m) => {
		const match = m.filename.match(/^(\d+)_/);
		return match ? Math.max(max, Number.parseInt(match[1], 10)) : max;
	}, 0);
	const nextSeq = String(maxSeq + 1).padStart(4, "0");
	const filename = `${nextSeq}_${slug.toLowerCase()}.sql`;
	const fullPath = join(migrationsDir, filename);
	writeFileSync(fullPath, `-- Migration: ${filename}\n\n`, "utf8");
	return { filename, path: fullPath };
}
