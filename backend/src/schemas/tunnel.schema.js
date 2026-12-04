export const BrowserDownloadSchema = {
	params: {
		type: "object",
		required: ["filename"],
		properties: {
			filename: { type: "string", minLength: 1 },
		},
	},
};
