/**
 * Base HTTP-aware application error mapped cleanly by the global error handler.
 */
export class AppError extends Error {
	constructor(statusCode, message, code = "ERROR") {
		super(message);
		this.name = this.constructor.name;
		this.statusCode = statusCode;
		this.code = code;
	}
}

export class BadRequestError extends AppError {
	constructor(message = "Некорректный запрос") {
		super(400, message, "BAD_REQUEST");
	}
}

export class UnauthorizedError extends AppError {
	constructor(message = "Требуется авторизация") {
		super(401, message, "UNAUTHORIZED");
	}
}

export class ForbiddenError extends AppError {
	constructor(message = "Доступ запрещён") {
		super(403, message, "FORBIDDEN");
	}
}

export class NotFoundError extends AppError {
	constructor(message = "Не найдено") {
		super(404, message, "NOT_FOUND");
	}
}

export class ConflictError extends AppError {
	constructor(message = "Конфликт данных") {
		super(409, message, "CONFLICT");
	}
}
