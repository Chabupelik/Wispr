import pg from "pg";

const { Pool } = pg;

/**
 * Creates a configured PostgreSQL connection pool.
 */
export function createDbPool(databaseUrl) {
	return new Pool({ connectionString: databaseUrl });
}

/**
 * Waits until PostgreSQL accepts connections, retrying briefly during container boot.
 */
export async function waitForDatabase(pool, { maxAttempts = 15, delayMs = 1000 } = {}) {
	let lastError;
	for (let attempt = 1; attempt <= maxAttempts; attempt++) {
		try {
			await pool.query("SELECT 1");
			return;
		} catch (err) {
			lastError = err;
			if (attempt < maxAttempts) {
				await new Promise((r) => setTimeout(r, delayMs));
			}
		}
	}
	throw lastError;
}
