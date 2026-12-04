import { BadRequestError } from "../core/errors.js";

/**
 * Records desktop telemetry lifecycle events (`open`, `login`, `close`).
 */
export class DeviceService {
	constructor({ deviceEventRepo }) {
		this.deviceEventRepo = deviceEventRepo;
	}

	async logEvent({ device_id, event_type, browser_type }, user = null) {
		if (!device_id || !event_type || !browser_type) {
			throw new BadRequestError("Missing required fields");
		}

		await this.deviceEventRepo.create({
			deviceId: device_id,
			userId: user ? user.id : null,
			eventType: event_type,
			browserType: browser_type,
		});

		return { status: "ok" };
	}
}
