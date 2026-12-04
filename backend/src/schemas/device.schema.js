export const DeviceEventCreateSchema = {
	body: {
		type: "object",
		required: ["device_id", "event_type", "browser_type"],
		additionalProperties: true,
		properties: {
			device_id: { type: "string", minLength: 1 },
			event_type: { type: "string", minLength: 1 },
			browser_type: { type: "string", minLength: 1 },
		},
	},
};
