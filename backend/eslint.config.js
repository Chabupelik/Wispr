import js from "@eslint/js";
import globals from "globals";

export default [
	{
		ignores: ["node_modules/**", "migrations/**"],
	},
	js.configs.recommended,
	{
		files: ["src/**/*.js", "test/**/*.js"],
		languageOptions: {
			ecmaVersion: "latest",
			sourceType: "module",
			globals: {
				...globals.node,
			},
		},
		rules: {
			"no-empty": ["error", { allowEmptyCatch: true }],
			"no-unused-vars": [
				"error",
				{
					argsIgnorePattern: "^_",
					caughtErrorsIgnorePattern: "^_",
					varsIgnorePattern: "^_",
				},
			],
		},
	},
];
