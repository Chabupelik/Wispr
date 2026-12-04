/**
 * Tracks live WISP WebSocket upgrade TCP sockets per user ID.
 */
export class SocketRegistry {
	constructor() {
		this.socketsByUser = new Map();
		this.pendingTimers = new Set();
	}

	register(userId, socket) {
		const key = String(userId);
		const set = this.socketsByUser.get(key) || new Set();
		set.add(socket);
		this.socketsByUser.set(key, set);

		socket.on("close", () => {
			const current = this.socketsByUser.get(key);
			if (current) {
				current.delete(socket);
				if (current.size === 0) {
					this.socketsByUser.delete(key);
				}
			}
		});
	}

	hasSockets(userId) {
		const set = this.socketsByUser.get(String(userId));
		return Boolean(set && set.size > 0);
	}

	/**
	 * Returns true if closing this socket leaves no more active sockets for the user.
	 */
	isLastSocket(userId, socket) {
		const set = this.socketsByUser.get(String(userId));
		return !set || set.size === 0 || (set.size === 1 && set.has(socket));
	}

	closeUserSockets(userId) {
		const key = String(userId);
		const set = this.socketsByUser.get(key);
		if (!set) return;

		for (const socket of set) {
			try {
				socket.destroy();
			} catch (_) {}
		}
		this.socketsByUser.delete(key);
	}

	closeUserSocketsDelayed(userId, delayMs = 3000) {
		const key = String(userId);
		const timer = setTimeout(() => {
			this.pendingTimers.delete(timer);
			this.closeUserSockets(key);
		}, delayMs);
		if (timer.unref) timer.unref();
		this.pendingTimers.add(timer);
	}

	closeAll() {
		for (const timer of this.pendingTimers) {
			clearTimeout(timer);
		}
		this.pendingTimers.clear();
		for (const set of this.socketsByUser.values()) {
			for (const socket of set) {
				try {
					socket.destroy();
				} catch (_) {}
			}
		}
		this.socketsByUser.clear();
	}
}
