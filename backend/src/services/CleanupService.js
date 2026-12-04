/**
 * Periodic database retention cleanup for device events and WISP access logs.
 */
export class CleanupService {
	constructor({ deviceEventRepo, wispLogRepo, settings }) {
		this.deviceEventRepo = deviceEventRepo;
		this.wispLogRepo = wispLogRepo;
		this.settings = settings;
		this.deviceEventsTimer = null;
		this.wispLogsTimer = null;
	}

	start() {
		if (!this.deviceEventsTimer) {
			this.deviceEventsTimer = setInterval(async () => {
				try {
					await this.deviceEventRepo.deleteOlderThanDays(
						this.settings.deviceEventsRetentionDays,
					);
				} catch (e) {
					console.error("[DEVICE EVENTS CLEANUP ERROR]", e);
				}
			}, 24 * 60 * 60 * 1000);
			if (this.deviceEventsTimer.unref) this.deviceEventsTimer.unref();
		}

		if (!this.wispLogsTimer) {
			this.wispLogsTimer = setInterval(async () => {
				try {
					await this.wispLogRepo.deleteOlderThanDays(
						this.settings.wispLogsRetentionDays,
					);
				} catch (e) {
					console.error("[WISP LOGS CLEANUP ERROR]", e);
				}
			}, 12 * 60 * 60 * 1000);
			if (this.wispLogsTimer.unref) this.wispLogsTimer.unref();
		}
	}

	stop() {
		if (this.deviceEventsTimer) {
			clearInterval(this.deviceEventsTimer);
			this.deviceEventsTimer = null;
		}
		if (this.wispLogsTimer) {
			clearInterval(this.wispLogsTimer);
			this.wispLogsTimer = null;
		}
	}
}
