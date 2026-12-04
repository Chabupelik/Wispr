import { BaseRepository } from "./BaseRepository.js";
import { DeviceEventModel } from "../models/index.js";

export class DeviceEventRepository extends BaseRepository {
	async create({ deviceId, userId = null, eventType, browserType }) {
		await this.query(
			`INSERT INTO device_events (device_id, user_id, event_type, browser_type)
			 VALUES ($1, $2, $3, $4)`,
			[deviceId, userId, eventType, browserType],
		);
	}

	async findRecent({ username, limit = 50 } = {}) {
		let sql = `
			SELECT d.id, d.device_id, d.user_id, d.event_type, d.browser_type, d.created_at,
			       u.username, h.name AS device_name
			FROM device_events d
			LEFT JOIN users u ON d.user_id = u.id
			LEFT JOIN hwid_names h ON d.device_id = h.hwid
		`;
		const params = [];
		if (username) {
			sql += ` WHERE u.username ILIKE $1 OR d.device_id ILIKE $1`;
			params.push(`%${username}%`);
		}
		params.push(limit);
		sql += ` ORDER BY d.created_at DESC LIMIT $${params.length}`;

		const rows = await this.queryAll(sql, params);
		return rows.map(DeviceEventModel.fromRow);
	}

	async getLatestHwidPerUser() {
		const rows = await this.queryAll(`
			SELECT DISTINCT ON (d.user_id) d.user_id, d.device_id AS hwid, h.name AS hwid_name
			FROM device_events d
			LEFT JOIN hwid_names h ON d.device_id = h.hwid
			WHERE d.user_id IS NOT NULL
			ORDER BY d.user_id, d.created_at DESC
		`);
		return rows;
	}

	async deleteAll() {
		await this.query("DELETE FROM device_events");
	}

	async deleteOlderThanDays(days) {
		await this.query(
			`DELETE FROM device_events WHERE created_at < NOW() - ($1::int * INTERVAL '1 day')`,
			[days],
		);
	}
}
