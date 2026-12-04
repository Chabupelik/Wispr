import { BaseRepository } from "./BaseRepository.js";

export class HwidRepository extends BaseRepository {
	async upsertName({ hwid, name }) {
		await this.query(
			`INSERT INTO hwid_names (hwid, name)
			 VALUES ($1, $2)
			 ON CONFLICT (hwid) DO UPDATE SET name = $2`,
			[hwid, name],
		);
	}
}
