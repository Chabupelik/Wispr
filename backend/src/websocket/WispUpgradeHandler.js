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
			socket.write(`${statusLine}\r\n\r\n`);
		} catch (_) {}
		try {
			socket.destroy();
		} catch (_) {}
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

		const sigCheck = this.security.verifyWispSignature(
			token,
			req.headers["x-wisp-timestamp"],
			req.headers["x-wisp-signature"],
		);
		if (!sigCheck.ok) {
			console.warn(`[WISP AUTH] ${sigCheck.reason}`);
			this._reject(socket, "HTTP/1.1 403 Forbidden");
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

		try {
			const activeSession = await this.redis.get(`session:${userId}`);
			if (activeSession) {
				const sessionData = JSON.parse(activeSession);
				if (sessionData.deviceHash && sessionData.deviceHash !== deviceHash) {
					console.warn(`[WISP AUTH] Отклонен сокет для user ${userId}: несовпадение deviceHash`);
					this._reject(socket, "HTTP/1.1 403 Forbidden");
					return;
				}
			}
		} catch (redisErr) {
			console.error("[WISP REDIS ERROR]", redisErr);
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

			if (socket.destroyed) return;

			this.wss.handleUpgrade(req, socket, head, (clientWs) => {
				socket.setNoDelay(true);
				socket.setKeepAlive(true, 15000);

				this.trafficService.resetSession(userId);
				const session = new WispSession(clientWs, this.security.getWispAesKey(), {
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
