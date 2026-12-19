import { BadRequestError } from "../core/errors.js";

/**
 * Administrative operations exposed to the Telegram management bot.
 */
export class AdminService {
	constructor({
		userRepo,
		deviceEventRepo,
		wispLogRepo,
		hwidRepo,
		trafficService,
		tunnelService,
		socketRegistry,
		sseService,
	}) {
		this.userRepo = userRepo;
		this.deviceEventRepo = deviceEventRepo;
		this.wispLogRepo = wispLogRepo;
		this.hwidRepo = hwidRepo;
		this.trafficService = trafficService;
		this.tunnelService = tunnelService;
		this.socketRegistry = socketRegistry;
		this.sseService = sseService;
	}

	sendCommand({ user_id, command }) {
		if (!user_id || !command) {
			throw new BadRequestError("user_id и command обязательны");
		}
		console.log(`[ADMIN CMD RECV] user_id: ${user_id}, command: ${command}`);
		const delivered = this.sseService.sendCommand(user_id, command);

		if (command === "norm") {
			this.socketRegistry.closeUserSocketsDelayed(user_id, 3000);
		}
		return { status: "ok", delivered };
	}

	async saveHwidName({ hwid, name }) {
		if (!hwid || !name) {
			throw new BadRequestError("hwid and name required");
		}
		await this.hwidRepo.upsertName({ hwid, name });
		return { status: "ok" };
	}

	async getTraffic() {
		const [allUsers, latestHwids] = await Promise.all([
			this.userRepo.listAll(),
			this.deviceEventRepo.getLatestHwidPerUser(),
		]);

		const hwidMap = new Map(
			latestHwids.map((row) => [row.user_id, { hwid: row.hwid, name: row.hwid_name }]),
		);

		const users = await Promise.all(
			allUsers.map(async (u) => {
				const totalBytes = await this.trafficService.getTotalBytes(u.id);
				const sessionBytes = this.trafficService.getSessionBytes(u.id);
				const domain = this.tunnelService.getAssignedDomain(u.id);
				const connected = this.socketRegistry.hasSockets(u.id);
				const hwidInfo = hwidMap.get(u.id) || null;

				return {
					id: u.id,
					username: u.username,
					telegram_id: u.telegram_id,
					is_active: u.is_active,
					connected,
					domain,
					sessionBytes,
					totalBytes,
					hwid: hwidInfo ? hwidInfo.hwid : null,
					hwid_name: hwidInfo ? hwidInfo.name : null,
				};
			}),
		);

		return { status: "ok", users };
	}

	async getDeviceEvents({ username } = {}) {
		const events = await this.deviceEventRepo.findRecent({ username, limit: 50 });
		return { status: "ok", events };
	}

	async clearDeviceEvents() {
		await this.deviceEventRepo.deleteAll();
		return { status: "ok" };
	}

	async getWispLogs({ page = 0, limit = 10, username } = {}) {
		const { events, total } = await this.wispLogRepo.findPaginated({ page, limit, username });
		return { status: "ok", events, total };
	}

	async clearWispLogs() {
		await this.wispLogRepo.deleteAll();
		return { status: "ok" };
	}

	async getWispStats({ page = 0, limit = 10, username, start_date, end_date } = {}) {
		const res = await this.wispLogRepo.getStatsPaginated({
			page,
			limit,
			username,
			startDate: start_date,
			endDate: end_date,
		});
		return { status: "ok", ...res };
	}

	async listUsers() {
		const users = await this.userRepo.listAll();
		return { status: "ok", users };
	}

	async updateUser(id, { username }) {
		if (!username) {
			throw new BadRequestError("Имя не может быть пустым");
		}
		await this.userRepo.updateUsername(id, username);
		return { status: "ok" };
	}

	async deleteUser(id) {
		console.log(`[DEBUG DELETE] Attempting to delete user ${id}`);
		const deletedCount = await this.userRepo.deleteById(id);
		console.log(`[DEBUG DELETE] DB delete result: ${deletedCount}`);

		this.socketRegistry.closeUserSockets(id);
		console.log(`[ADMIN] Wisp sockets for deleted user ${id} closed.`);
		return { status: "ok" };
	}
}
