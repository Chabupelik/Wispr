import { BaseRepository } from "./BaseRepository.js";
import { WhitelistModel } from "../models/index.js";

export class WhitelistRepository extends BaseRepository {
	async findAll() {
		const rows = await this.queryAll(
			"SELECT id, type, value, name, created_at FROM whitelists",
		);
		return rows.map(WhitelistModel.fromRow);
	}

	async upsert({ type, value, name = null }) {
		await this.query(
			`INSERT INTO whitelists (type, value, name)
			 VALUES ($1, $2, $3)
			 ON CONFLICT (type, value) DO UPDATE SET name = EXCLUDED.name`,
			[type, value, name],
		);
	}

	async deleteByTypeAndValue({ type, value }) {
		await this.query(
			"DELETE FROM whitelists WHERE type = $1 AND value = $2",
			[type, value],
		);
	}
}
