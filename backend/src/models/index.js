/**
 * Domain models mapping PostgreSQL table rows into typed plain objects.
 */
export class UserModel {
	static table = "users";

	static fromRow(row) {
		if (!row) return null;
		return {
			id: row.id,
			username: row.username,
			telegram_id: row.telegram_id ?? null,
			is_active: row.is_active ?? true,
			created_at: row.created_at ?? null,
		};
	}
}

export class WhitelistModel {
	static table = "whitelists";

	static fromRow(row) {
		if (!row) return null;
		return {
			id: row.id,
			type: row.type,
			value: row.value,
			name: row.name ?? null,
			created_at: row.created_at ?? null,
		};
	}
}

export class DeviceEventModel {
	static table = "device_events";

	static fromRow(row) {
		if (!row) return null;
		return {
			id: row.id,
			device_id: row.device_id,
			user_id: row.user_id ?? null,
			event_type: row.event_type,
			browser_type: row.browser_type,
			created_at: row.created_at,
			username: row.username ?? null,
			device_name: row.device_name ?? null,
		};
	}
}

export class WispAccessLogModel {
	static table = "wisp_access_logs";

	static fromRow(row) {
		if (!row) return null;
		return {
			id: row.id,
			telegram_id: row.telegram_id ?? null,
			target_host: row.target_host,
			target_port: row.target_port,
			created_at: row.created_at,
			username: row.username ?? null,
		};
	}
}

export class HwidNameModel {
	static table = "hwid_names";

	static fromRow(row) {
		if (!row) return null;
		return {
			hwid: row.hwid,
			name: row.name,
			created_at: row.created_at ?? null,
		};
	}
}
