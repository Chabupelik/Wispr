/**
 * Base data-access class wrapping PostgreSQL queries.
 */
export class BaseRepository {
	constructor(db) {
		this.db = db;
	}

	async query(sql, params = []) {
		return this.db.query(sql, params);
	}

	async queryOne(sql, params = []) {
		const res = await this.db.query(sql, params);
		return res.rows[0] || null;
	}

	async queryAll(sql, params = []) {
		const res = await this.db.query(sql, params);
		return res.rows;
	}
}
