import { BaseRepository } from "./BaseRepository.js";
import { UserModel } from "../models/index.js";

export class UserRepository extends BaseRepository {
	async findById(id) {
		const row = await this.queryOne(
			"SELECT id, username, is_active, created_at, telegram_id FROM users WHERE id = $1",
			[id],
		);
		return UserModel.fromRow(row);
	}

	async findByTelegramId(telegramId) {
		const row = await this.queryOne(
			"SELECT id, username, is_active, created_at, telegram_id FROM users WHERE telegram_id = $1",
			[String(telegramId)],
		);
		return UserModel.fromRow(row);
	}

	async create({ username, telegramId }) {
		const row = await this.queryOne(
			"INSERT INTO users (username, telegram_id) VALUES ($1, $2) RETURNING id, username, is_active, created_at, telegram_id",
			[username, String(telegramId)],
		);
		return UserModel.fromRow(row);
	}

	async listAll() {
		const rows = await this.queryAll(
			"SELECT id, username, is_active, created_at, telegram_id FROM users ORDER BY id ASC",
		);
		return rows.map(UserModel.fromRow);
	}

	async updateUsername(id, username) {
		await this.query("UPDATE users SET username = $1 WHERE id = $2", [username, id]);
	}

	async deleteById(id) {
		const res = await this.query("DELETE FROM users WHERE id = $1", [id]);
		return res.rowCount;
	}
}
