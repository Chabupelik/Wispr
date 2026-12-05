import crypto from "node:crypto";
import {
	BadRequestError,
	ConflictError,
	ForbiddenError,
	NotFoundError,
	UnauthorizedError,
} from "../core/errors.js";
import {
	computeProofHmac,
	deriveSpake2SessionKeys,
	runSpake2ServerB,
	verifyProofHmac,
} from "../core/spake2.js";

const SERVER_SPAKE2_ID = "wispr-server";
const MAX_OTP_ATTEMPTS = 5;
const EXCHANGE_PENDING_TTL_SECONDS = 60;

/**
 * Handles user registration, one-time OTP generation, SPAKE2 zero-knowledge exchange,
 * HWID-bound JWT tokens, per-session encryption keys, and logout.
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
			throw new Error("Ошибка БД при регистрации (возможно имя уже занято)", { cause: err });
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

		let identity = null;
		for (let i = 0; i < 16; i++) {
			const candidate = crypto.randomInt(1000, 10000).toString();
			const occupied = await this.redis.get(`otp_id:${candidate}`);
			if (!occupied) {
				identity = candidate;
				break;
			}
		}
		if (!identity) {
			throw new Error("Не удалось выделить идентификатор одноразового кода");
		}

		const secret = crypto.randomInt(10000000, 100000000).toString();
		const expiresIn = this.settings.otpTtlSeconds;

		await this.redis.set(
			`otp_id:${identity}`,
			JSON.stringify({
				userId: user.id,
				username: user.username,
				secret,
				attempts: 0,
				expiresAt: Date.now() + expiresIn * 1000,
			}),
			{ EX: expiresIn },
		);

		const code = `${identity}-${secret}`;
		console.log(`[AUTH OTP] Сгенерирован OTP #${identity} для @${user.username} (действителен ${expiresIn}с)`);
		return { status: "ok", code, expiresIn };
	}

	async exchangeStart({ identity, point, device_id }) {
		const idClean = String(identity || "").trim();
		if (!idClean || !point) {
			throw new BadRequestError("identity и point обязательны");
		}

		const raw = await this.redis.get(`otp_id:${idClean}`);
		if (!raw) {
			throw new BadRequestError("Неверный или истекший код");
		}

		const otpData = JSON.parse(raw);
		if (otpData.expiresAt && otpData.expiresAt <= Date.now()) {
			await this.redis.del(`otp_id:${idClean}`).catch(() => {});
			throw new BadRequestError("Истекший код");
		}

		if ((otpData.attempts || 0) >= MAX_OTP_ATTEMPTS) {
			await this.redis.del(`otp_id:${idClean}`).catch(() => {});
			throw new BadRequestError("Превышено число попыток ввода кода");
		}

		const nextAttempts = (otpData.attempts || 0) + 1;
		const remainingTtl = otpData.expiresAt
			? Math.max(1, Math.ceil((otpData.expiresAt - Date.now()) / 1000))
			: this.settings.otpTtlSeconds;

		await this.redis.set(
			`otp_id:${idClean}`,
			JSON.stringify({ ...otpData, attempts: nextAttempts }),
			{ EX: remainingTtl },
		);

		let outboundMsgB;
		let masterKey;
		try {
			const inboundBuf = Buffer.from(String(point), "base64");
			({ outboundMsgB, masterKey } = runSpake2ServerB({
				password: otpData.secret,
				idA: idClean,
				idB: SERVER_SPAKE2_ID,
				inboundMsgA: inboundBuf,
			}));
		} catch {
			throw new BadRequestError("Невалидная точка обмена SPAKE2");
		}

		const keys = deriveSpake2SessionKeys(masterKey);
		masterKey.fill(0);

		const exchangeId = crypto.randomBytes(16).toString("hex");
		const deviceId = device_id || "desktop-unknown";

		await this.redis.set(
			`spake_pending:${exchangeId}`,
			JSON.stringify({
				userId: otpData.userId,
				username: otpData.username,
				identity: idClean,
				deviceId,
				confirmClientKey: keys.confirmClientKey.toString("base64"),
				confirmServerKey: keys.confirmServerKey.toString("base64"),
				apiKey: keys.apiEncKey.toString("base64"),
				wispKey: keys.wispEncKey.toString("base64"),
				wispMacKey: keys.wispMacKey.toString("base64"),
				expiresAt: Date.now() + EXCHANGE_PENDING_TTL_SECONDS * 1000,
			}),
			{ EX: EXCHANGE_PENDING_TTL_SECONDS },
		);

		for (const k of Object.values(keys)) {
			k.fill(0);
		}

		return {
			status: "ok",
			exchange_id: exchangeId,
			point: outboundMsgB.toString("base64"),
		};
	}

	async exchangeConfirm({ exchange_id, proof, device_id }) {
		if (!exchange_id || !proof) {
			throw new BadRequestError("exchange_id и proof обязательны");
		}

		const pendingRaw = await this.redis.get(`spake_pending:${exchange_id}`);
		await this.redis.del(`spake_pending:${exchange_id}`).catch(() => {});

		if (!pendingRaw) {
			throw new BadRequestError("Сессия обмена SPAKE2 истекла или не найдена");
		}

		const pending = JSON.parse(pendingRaw);
		if (pending.expiresAt && pending.expiresAt <= Date.now()) {
			throw new BadRequestError("Сессия обмена SPAKE2 истекла");
		}

		const deviceId = device_id || "desktop-unknown";
		if (pending.deviceId !== deviceId) {
			throw new ForbiddenError("Несовпадение аппаратного идентификатора");
		}

		const confirmClientKey = Buffer.from(pending.confirmClientKey, "base64");
		const proofOk = verifyProofHmac(confirmClientKey, [exchange_id, ":", deviceId], proof);
		confirmClientKey.fill(0);

		if (!proofOk) {
			const otpRaw = await this.redis.get(`otp_id:${pending.identity}`);
			if (otpRaw) {
				const otpData = JSON.parse(otpRaw);
				if ((otpData.attempts || 0) >= MAX_OTP_ATTEMPTS) {
					await this.redis.del(`otp_id:${pending.identity}`).catch(() => {});
				}
			}
			throw new ForbiddenError("Неверный одноразовый код");
		}

		await this.redis.del(`otp_id:${pending.identity}`).catch(() => {});

		const userId = pending.userId;
		const username = pending.username;
		const deviceHash = this.security.hashDeviceId(deviceId);

		await this.redis.set(
			`session:${userId}`,
			JSON.stringify({
				deviceHash,
				updatedAt: Date.now(),
				apiKey: pending.apiKey,
				wispKey: pending.wispKey,
				wispMacKey: pending.wispMacKey,
			}),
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

		const confirmServerKey = Buffer.from(pending.confirmServerKey, "base64");
		const serverProof = computeProofHmac(confirmServerKey, [exchange_id, ":", accessToken]).toString("base64");
		confirmServerKey.fill(0);

		const apiKeyBuf = Buffer.from(pending.apiKey, "base64");
		const encryptedSession = this.security
			.encryptPayloadWithKey(apiKeyBuf, {
				accessToken,
				refreshToken,
				user: { id: userId, username },
				server_proof: serverProof,
			})
			.toString("base64");
		apiKeyBuf.fill(0);

		return {
			status: "ok",
			encrypted_session: encryptedSession,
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
		let existingSession = null;
		if (sessionRaw) {
			existingSession = JSON.parse(sessionRaw);
			if (existingSession.deviceHash && existingSession.deviceHash !== deviceHash) {
				throw new ForbiddenError("Сессия открыта на другом устройстве");
			}
		}

		await this.redis.set(
			`session:${user.id}`,
			JSON.stringify({
				...(existingSession || {}),
				deviceHash,
				updatedAt: Date.now(),
			}),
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
