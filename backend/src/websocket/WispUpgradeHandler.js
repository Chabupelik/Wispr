import { WebSocket, WebSocketServer } from "ws";
import { WispSession } from "../services/WispGateway.js";

/**
 * Handles HTTP Upgrade requests for `/v1/live/<jwt>` WISP WebSocket sessions.
 */
export class WispUpgradeHandler {
	constructor({
		firewallService,
		security,
		redis,
		userRepo,
		socketRegistry,
		trafficService,
		tunnelService,
		logService,
	}) {
		this.firewallService = firewallService;
		this.security = security;
		this.redis = redis;
		this.userRepo = userRepo;
		this.socketRegistry = socketRegistry;
		this.trafficService = trafficService;
		this.tunnelService = tunnelService;
		this.logService = logService;

		this.wss = new WebSocketServer({
			noServer: true,
			perMessageDeflate: false,
			maxPayload: 16 * 1024 * 1024,
		});
	}

	_extractClientIp(req, socket) {
		let clientIp = req.headers["x-forwarded-for"] || socket.remoteAddress;
		if (clientIp && typeof clientIp === "string") {
			clientIp = clientIp.split(",")[0].trim();
		}
		return clientIp;
	}

	_reject(socket, statusLine = "HTTP/1.1 403 Forbidden") {
		try {
			socket.end(`${statusLine}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n`, () => {
				try {
					socket.destroy();
				} catch (_) {}
			});
		} catch (_) {
			try {
				socket.destroy();
			} catch (_) {}
		}
	}

	async handleUpgrade(req, socket, head) {
		if (socket.__wispHandled) {
			console.warn("[WISP GATEWAY] Повторный upgrade на сокет — игнорируем");
			return;
		}

		const clientIp = this._extractClientIp(req, socket);
		if (!this.firewallService.isIpAllowed(clientIp)) {
			console.warn(`[FIREWALL WISP] Blocked upgrade from IP: ${clientIp}`);
			this._reject(socket, "HTTP/1.1 403 Forbidden");
			return;
		}

		const liveMatch = (req.url || "").match(/\/v1\/live\/([^/?]+)/);
		if (!liveMatch) {
			socket.end();
			return;
		}

		const token = decodeURIComponent(liveMatch[1]);
		if (!token) {
			this._reject(socket, "HTTP/1.1 401 Unauthorized");
			return;
		}

		let decoded;
		try {
			decoded = this.security.verifyJwt(token);
		} catch {
			this._reject(socket, "HTTP/1.1 403 Forbidden");
			return;
		}

		const userId = decoded.id;
		const deviceHash = decoded.deviceHash || "unknown";

		let sessionData = null;
		try {
			const activeSession = await this.redis.get(`session:${userId}`);
			if (activeSession) {
				sessionData = JSON.parse(activeSession);
			}
		} catch (redisErr) {
			console.error("[WISP REDIS ERROR]", redisErr);
		}

		if (!sessionData || !sessionData.wispKey || !sessionData.wispMacKey) {
			console.warn(`[WISP AUTH] Отклонен сокет для user ${userId}: отсутствует SPAKE2 сессия`);
			this._reject(socket, "HTTP/1.1 403 Forbidden");
			return;
		}

		if (sessionData.deviceHash && sessionData.deviceHash !== deviceHash) {
			console.warn(`[WISP AUTH] Отклонен сокет для user ${userId}: несовпадение deviceHash`);
			this._reject(socket, "HTTP/1.1 403 Forbidden");
			return;
		}

		const wispMacKey = Buffer.from(sessionData.wispMacKey, "base64");
		const sigCheck = this.security.verifyWispSignatureWithKey(
			wispMacKey,
			token,
			req.headers["x-wisp-timestamp"],
			req.headers["x-wisp-signature"],
		);
		wispMacKey.fill(0);

		if (!sigCheck.ok) {
			console.warn(`[WISP AUTH] ${sigCheck.reason}`);
			this._reject(socket, "HTTP/1.1 403 Forbidden");
			return;
		}

		const wispAesKey = Buffer.from(sessionData.wispKey, "base64");
		if (wispAesKey.length !== 32) {
			wispAesKey.fill(0);
			this._reject(socket, "HTTP/1.1 403 Forbidden");
			return;
		}

		this.socketRegistry.closeUserSockets(userId);
		socket.__wispHandled = true;
		this.socketRegistry.register(userId, socket);

		try {
			console.log(`[WISP GATEWAY] Wisp-туннель активен для user_id: ${userId} (${deviceHash})`);

			let telegramId = null;
			try {
				const user = await this.userRepo.findById(userId);
				if (user) telegramId = user.telegram_id;
			} catch (err) {
				console.error("[WISP DB ERROR]", err);
			}

			if (socket.destroyed) {
				wispAesKey.fill(0);
				return;
			}

			this.wss.handleUpgrade(req, socket, head, (clientWs) => {
				socket.setNoDelay(true);
				socket.setKeepAlive(true, 15000);

				this.trafficService.resetSession(userId);
				const session = new WispSession(clientWs, wispAesKey, {
					telegramId,
					logService: this.logService,
					onTraffic: (bytesLen) => this.trafficService.addBytes(userId, bytesLen),
				});

				clientWs.isAlive = true;
				clientWs.on("pong", () => {
					clientWs.isAlive = true;
				});

				const pingInterval = setInterval(() => {
					if (clientWs.readyState !== WebSocket.OPEN) return;
					if (!clientWs.isAlive) {
						console.warn(`[WISP GATEWAY] Heartbeat timeout for user ${userId}, terminating socket`);
						clientWs.terminate();
						return;
					}
					clientWs.isAlive = false;
					clientWs.ping();
				}, 20000);
				if (pingInterval.unref) pingInterval.unref();

				clientWs.on("message", (data) => {
					clientWs.isAlive = true;
					session.handleIncomingEncrypted(data);
				});

				let cleanedUp = false;
				const cleanupWs = () => {
					if (cleanedUp) return;
					cleanedUp = true;
					clearInterval(pingInterval);
					session.cleanup();
					wispAesKey.fill(0);
					this.trafficService.flushUser(userId);
					if (this.socketRegistry.isLastSocket(userId, socket)) {
						this.tunnelService.releaseDomain(userId);
					}
				};

				clientWs.on("close", cleanupWs);
				clientWs.on("error", () => {
					cleanupWs();
					try {
						clientWs.terminate();
					} catch (_) {}
				});

				session.start();
			});
		} catch (e) {
			wispAesKey.fill(0);
			console.error("[WISP ROUTE ERROR]", e);
			try {
				socket.destroy();
			} catch (_) {}
		}
	}

	close() {
		try {
			this.wss.close();
		} catch (_) {}
	}
}
