/**
 * Manages Server-Sent Events streams for remote desktop control commands.
 */
export class SseService {
	constructor() {
		this.clientsByUser = new Map();
		this.pingTimer = null;
	}

	start() {
		if (this.pingTimer) return;
		this.pingTimer = setInterval(() => {
			for (const [userId, userClients] of this.clientsByUser.entries()) {
				for (const client of userClients) {
					if (client.destroyed || client.writableEnded || !client.writable) {
						userClients.delete(client);
						try {
							client.destroy();
						} catch (_) {}
						continue;
					}
					try {
						client.write(": ping\n\n");
					} catch (_) {
						userClients.delete(client);
						try {
							client.destroy();
						} catch (_) {}
					}
				}
				if (userClients.size === 0) {
					this.clientsByUser.delete(userId);
				}
			}
		}, 20000);
		if (this.pingTimer.unref) this.pingTimer.unref();
	}

	async subscribe(userId, req, reply) {
		reply.hijack();

		const res = reply.raw;
		if (req.raw.socket) {
			req.raw.socket.setKeepAlive(true, 15000);
			req.raw.socket.setNoDelay(true);
		}

		const headers = {
			"Content-Type": "text/event-stream",
			"Cache-Control": "no-cache, no-transform",
			Connection: "keep-alive",
			"X-Accel-Buffering": "no",
		};
		const origin = req.headers.origin;
		if (origin) {
			headers["Access-Control-Allow-Origin"] = origin;
			headers["Access-Control-Allow-Credentials"] = "true";
			headers.Vary = "Origin";
		} else {
			headers["Access-Control-Allow-Origin"] = "*";
		}

		res.writeHead(200, headers);
		if (typeof res.flushHeaders === "function") {
			res.flushHeaders();
		}
		res.write('data: {"cmd":"connected"}\n\n');

		const key = String(userId);
		if (!this.clientsByUser.has(key)) {
			this.clientsByUser.set(key, new Set());
		}
		this.clientsByUser.get(key).add(res);

		let resolveConn;
		const connPromise = new Promise((resolve) => {
			resolveConn = resolve;
		});

		const cleanup = () => {
			const current = this.clientsByUser.get(key);
			if (current) {
				current.delete(res);
				if (current.size === 0) {
					this.clientsByUser.delete(key);
				}
			}
			if (resolveConn) {
				resolveConn();
				resolveConn = null;
			}
			try {
				res.destroy();
			} catch (_) {}
		};

		req.raw.on("close", cleanup);
		req.raw.on("error", cleanup);
		res.on("close", cleanup);
		res.on("error", cleanup);

		await connPromise;
	}

	sendCommand(userId, command) {
		const clients = this.clientsByUser.get(String(userId));
		if (!clients || clients.size === 0) {
			console.warn(`[SSE] No active SSE clients for user ${userId} (cmd=${command})`);
			return 0;
		}

		const frame = `data: ${JSON.stringify({ cmd: command })}\n\n`;
		let delivered = 0;
		for (const client of clients) {
			try {
				client.write(frame);
				delivered++;
			} catch (_) {}
		}

		if (delivered === 0) {
			console.warn(`[SSE] No active SSE clients for user ${userId} (cmd=${command})`);
		} else {
			console.log(`[SSE] Sent cmd=${command} to ${delivered} client(s) for user ${userId}`);
		}
		return delivered;
	}

	stop() {
		if (this.pingTimer) {
			clearInterval(this.pingTimer);
			this.pingTimer = null;
		}
		for (const clients of this.clientsByUser.values()) {
			for (const res of clients) {
				try {
					res.destroy();
				} catch (_) {}
			}
		}
		this.clientsByUser.clear();
	}
}
