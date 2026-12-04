export const RegisterSchema = {
	body: {
		type: "object",
		required: ["user_id"],
		additionalProperties: true,
		properties: {
			username: { type: "string" },
			user_id: { anyOf: [{ type: "string" }, { type: "integer" }] },
		},
	},
};

export const OtpGenerateSchema = {
	body: {
		type: "object",
		required: ["user_id"],
		additionalProperties: true,
		properties: {
			user_id: { anyOf: [{ type: "string" }, { type: "integer" }] },
			username: { type: "string" },
		},
	},
};

export const ExchangeStartSchema = {
	body: {
		type: "object",
		required: ["identity", "point"],
		additionalProperties: true,
		properties: {
			identity: { type: "string", minLength: 1, maxLength: 64 },
			point: { type: "string", minLength: 1, maxLength: 128 },
			device_id: { type: "string" },
		},
	},
};

export const ExchangeConfirmSchema = {
	body: {
		type: "object",
		required: ["exchange_id", "proof"],
		additionalProperties: true,
		properties: {
			exchange_id: { type: "string", minLength: 1, maxLength: 128 },
			proof: { type: "string", minLength: 1, maxLength: 128 },
			device_id: { type: "string" },
		},
	},
};

export const RefreshSchema = {
	body: {
		type: "object",
		additionalProperties: true,
		nullable: true,
		properties: {
			refresh_token: { type: "string" },
			device_id: { type: "string" },
		},
	},
};
