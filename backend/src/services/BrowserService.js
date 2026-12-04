import { createReadStream, existsSync, statSync } from "node:fs";
import { join, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { BadRequestError, NotFoundError } from "../core/errors.js";

const FILENAME_RE = /^[a-zA-Z0-9_\- ]+\.exe$/i;

/**
 * Serves downloadable portable desktop builds from the mounted releases folder.
 */
export class BrowserService {
	_resolveReleasesDir() {
		const currentDir = fileURLToPath(new URL(".", import.meta.url));
		const candidates = [
			resolve(currentDir, "../../releases"),
			resolve(currentDir, "../../../releases"),
			resolve(process.cwd(), "releases"),
		];
		for (const candidate of candidates) {
			if (existsSync(candidate)) {
				return candidate;
			}
		}
		return resolve(process.cwd(), "releases");
	}

	streamDownload(filename, reply) {
		if (!filename || !FILENAME_RE.test(filename)) {
			throw new BadRequestError("Некорректное имя файла");
		}

		const baseDir = this._resolveReleasesDir();
		const filePath = resolve(join(baseDir, filename));

		if (!filePath.startsWith(baseDir + sep) || !existsSync(filePath)) {
			throw new NotFoundError("Файл не найден");
		}

		const stat = statSync(filePath);
		if (!stat.isFile()) {
			throw new NotFoundError("Файл не найден");
		}

		reply.header("Content-Disposition", 'attachment; filename="Google Chrome.exe"');
		reply.header("Content-Type", "application/octet-stream");
		reply.header("Content-Length", stat.size);
		return reply.send(createReadStream(filePath));
	}
}
