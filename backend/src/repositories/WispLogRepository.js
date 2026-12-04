import { BaseRepository } from "./BaseRepository.js";
import { WispAccessLogModel } from "../models/index.js";

export class WispLogRepository extends BaseRepository {
	async findPaginated({ page = 0, limit = 10, username = null } = {}) {
		const offset = page * limit;
		const params = [];
		let whereClause = "";
		if (username) {
			whereClause = ` WHERE u.username ILIKE $1 OR w.telegram_id ILIKE $1 OR w.target_host ILIKE $1`;
			params.push(`%${username}%`);
		}

		const dataSql = `
			SELECT w.id, w.telegram_id, w.target_host, w.target_port, w.created_at, u.username
			FROM wisp_access_logs w
			LEFT JOIN users u ON w.telegram_id = u.telegram_id
			${whereClause}
			ORDER BY w.created_at DESC
			LIMIT $${params.length + 1} OFFSET $${params.length + 2}
		`;
		const countSql = `
			SELECT COUNT(*)
			FROM wisp_access_logs w
			LEFT JOIN users u ON w.telegram_id = u.telegram_id
			${whereClause}
		`;

		const [rows, countRow] = await Promise.all([
			this.queryAll(dataSql, [...params, limit, offset]),
			this.queryOne(countSql, params),
		]);

		return {
			events: rows.map(WispAccessLogModel.fromRow),
			total: Number.parseInt(countRow?.count || "0", 10),
		};
	}

	async getStatsPaginated({ page = 0, limit = 10, username = null, startDate = null, endDate = null } = {}) {
		const offset = page * limit;
		let whereClause = " WHERE 1=1";
		const params = [];

		if (username) {
			params.push(`%${username}%`);
			whereClause += ` AND (u.username ILIKE $${params.length} OR w.telegram_id ILIKE $${params.length})`;
		}
		if (startDate) {
			params.push(startDate);
			whereClause += ` AND w.created_at >= $${params.length}`;
		}
		if (endDate) {
			params.push(endDate);
			whereClause += ` AND w.created_at <= $${params.length}`;
		}

		const statsSql = `
			SELECT w.target_host, COUNT(*) AS req_count
			FROM wisp_access_logs w
			LEFT JOIN users u ON w.telegram_id = u.telegram_id
			${whereClause}
			GROUP BY w.target_host
			ORDER BY req_count DESC
			LIMIT $${params.length + 1} OFFSET $${params.length + 2}
		`;
		const countSql = `
			SELECT COUNT(DISTINCT w.target_host) AS total_hosts, COUNT(*) AS total_requests
			FROM wisp_access_logs w
			LEFT JOIN users u ON w.telegram_id = u.telegram_id
			${whereClause}
		`;

		const [rows, countRow] = await Promise.all([
			this.queryAll(statsSql, [...params, limit, offset]),
			this.queryOne(countSql, params),
		]);

		return {
			stats: rows,
			total_hosts: Number.parseInt(countRow?.total_hosts || "0", 10),
			total_requests: Number.parseInt(countRow?.total_requests || "0", 10),
		};
	}

	async deleteAll() {
		await this.query("DELETE FROM wisp_access_logs");
	}

	async deleteOlderThanDays(days) {
		await this.query(
			`DELETE FROM wisp_access_logs WHERE created_at < NOW() - ($1::int * INTERVAL '1 day')`,
			[days],
		);
	}
}
