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

export const OtpVerifySchema = {
	body: {
		type: "object",
		required: ["code"],
		additionalProperties: true,
		properties: {
			code: { type: "string", minLength: 1 },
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
