import { connect, createServer } from "node:net";

/** Run beside Godspeed in its isolated network namespace. The gateway sees only the socket. */
export function privateRelay(socketPath, port = 3000) {
	return createServer((browserSide) => {
		const serverSide = connect({ host: "127.0.0.1", port });
		browserSide.on("error", () => serverSide.destroy());
		serverSide.on("error", () => browserSide.destroy());
		browserSide.on("close", () => serverSide.destroy());
		serverSide.on("close", () => browserSide.destroy());
		browserSide.pipe(serverSide).pipe(browserSide);
	}).listen(socketPath);
}
