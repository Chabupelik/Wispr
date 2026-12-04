import crypto from "node:crypto";
import {
	BadRequestError,
	ConflictError,
	ForbiddenError,
	NotFoundError,
	UnauthorizedError,
} from "../core/errors.js";

/**
 * Handles user registration, Telegram OTP lifecycle, HWID-bound JWT tokens, and logout.
 */
export class AuthService {
	constructor({
		userRepo,
		deviceEventRepo,
		firewallService,
		socketRegistry,
		security,
		redis,
		settings,
	}) {
		this.userRepo = userRepo;
		this.deviceEventRepo = deviceEventRepo;
		this.firewallService = firewallService;
		this.socketRegistry = socketRegistry;
		this.security = security;
		this.redis = redis;
		this.settings = settings;
	}

	async register({ username, user_id }) {
		const assignedName = this.firewallService.getAllowedTgName(user_id);
		const resolvedName = assignedName || username;

		if (!resolvedName) {
			throw new BadRequestError("Логин обязателен");
		}
		if (!user_id) {
			throw new BadRequestError("user_id (telegram_id) обязателен");
		}

		const existing = await this.userRepo.findByTelegramId(user_id);
		if (existing) {
			throw new ConflictError("Пользователь уже существует");
		}

		try {
			const user = await this.userRepo.create({
				username: resolvedName,
				telegramId: user_id,
			});
			return { status: "ok", user: { id: user.id, username: user.username } };
		} catch (err) {
			console.error("[AUTH] Error registering user", err);
			throw new Error("Ошибка БД при регистрации (возможно имя уже занято)");
		}
	}

	async generateOtp({ user_id }) {
		if (!user_id) {
			throw new BadRequestError("user_id обязателен");
		}

		const user = await this.userRepo.findByTelegramId(user_id);
		if (!user || !user.is_active) {
			throw new NotFoundError("Пользователь не найден или заблокирован");
		}

		const otpCode = crypto.randomInt(100000, 999999).toString();
		await this.redis.set(
			`otp:${otpCode}`,
			JSON.stringify({ userId: user.id, username: user.username }),
			{ EX: this.settings.otpTtlSeconds },
		);

		console.log(`[AUTH OTP] Сгенерирован OTP для @${user.username} (действителен ${this.settings.otpTtlSeconds}с)`);
		return { status: "ok", code: otpCode, expiresIn: this.settings.otpTtlSeconds };
	}

	async verifyOtp({ code, device_id }) {
		if (!code) {
			throw new BadRequestError("Код обязателен");
		}

		const raw = await this.redis.get(`otp:${code}`);
		if (!raw) {
			throw new BadRequestError("Неверный или истекший код");
		}

		const data = JSON.parse(raw);
		await this.redis.del(`otp:${code}`);

		const userId = data.userId;
		const username = data.username;
		const deviceId = device_id || "desktop-unknown";
		const deviceHash = this.security.hashDeviceId(deviceId);

		await this.redis.set(
			`session:${userId}`,
			JSON.stringify({ deviceHash, updatedAt: Date.now() }),
			{ EX: this.settings.sessionOtpVerifyTtlSeconds },
		);

		const accessToken = this.security.signAccessToken({ id: userId, username, deviceHash });
		const refreshToken = this.security.signRefreshToken({ id: userId, deviceHash });

		try {
			await this.deviceEventRepo.create({
				deviceId,
				userId,
				eventType: "login",
				browserType: "hidden",
			});
		} catch (err) {
			console.error("[DEVICE EVENT LOGIN LOG ERROR]", err);
		}

		return {
			status: "ok",
			accessToken,
			refreshToken,
			user: { id: userId, username },
		};
	}

	async refresh(body, cookieHeader = "") {
		const { refresh_token, device_id } = body || {};
		const cookieToken = cookieHeader?.match(/refreshToken=([^;]+)/)?.[1];
		const tokenToVerify = refresh_token || cookieToken;

		if (!tokenToVerify) {
			throw new UnauthorizedError("Refresh token отсутствует");
		}

		let decoded;
		try {
			decoded = this.security.verifyJwt(tokenToVerify);
		} catch {
			throw new ForbiddenError("Невалидный refresh token");
		}

		const user = await this.userRepo.findById(decoded.id);
		if (!user || !user.is_active) {
			throw new ForbiddenError("Сессия недействительна");
		}

		if (!device_id || !decoded.deviceHash) {
			console.warn("[AUTH REFRESH] Попытка рефреша: отсутствует device_id или deviceHash");
			throw new ForbiddenError("Несовпадение аппаратного идентификатора");
		}

		if (!this.security.verifyDeviceHash(device_id, decoded.deviceHash)) {
			console.warn("[AUTH REFRESH] Попытка рефреша с несовпадающим device_id.");
			throw new ForbiddenError("Несовпадение аппаратного идентификатора");
		}

		const deviceHash = decoded.deviceHash;
		const sessionRaw = await this.redis.get(`session:${user.id}`);
		if (sessionRaw) {
			const sessionData = JSON.parse(sessionRaw);
			if (sessionData.deviceHash && sessionData.deviceHash !== deviceHash) {
				throw new ForbiddenError("Сессия открыта на другом устройстве");
			}
		}

		await this.redis.set(
			`session:${user.id}`,
			JSON.stringify({ deviceHash, updatedAt: Date.now() }),
			{ EX: this.settings.sessionRefreshTtlSeconds },
		);

		return {
			status: "ok",
			accessToken: this.security.signAccessToken({
				id: user.id,
				username: user.username,
				deviceHash,
			}),
			refreshToken: this.security.signRefreshToken({ id: user.id, deviceHash }),
			user: { id: user.id, username: user.username },
		};
	}

	async logout(user) {
		const userId = user.id;
		await this.redis.del(`session:${userId}`).catch(() => {});
		this.socketRegistry.closeUserSockets(userId);
		console.log(`[AUTH LOGOUT] Сессия и сокеты пользователя ${userId} сброшены`);
		return { status: "ok" };
	}
}
