extends RefCounted
## A server on this machine for the connection tests: opens WebSockets and answers any other
## request with "ok", encrypted with a certificate it signs itself, which can be replaced.
## Call poll() every frame.

const GUID := "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"

## Close code for whoever opens the room's socket (0: let them in).
var refuse_room: int = 0
## Requests that got as far as HTTP, by path.
var served: Array[String] = []
## Connections taken, whether or not they got that far.
var dialled: int = 0
var certificate: X509Certificate = null
## Where plain requests are sent on to, if anywhere.
var redirect_to: String = ""
var _tcp := TCPServer.new()
var _options: TLSOptions = null
var _peers: Array[Dictionary] = []


func _init(encrypted: bool = true) -> void:
	_tcp.listen(0, "127.0.0.1")
	if encrypted:
		new_certificate()


## Makes another certificate and shows it from now on.
func new_certificate() -> void:
	var crypto := Crypto.new()
	var key: CryptoKey = crypto.generate_rsa(2048)
	certificate = crypto.generate_self_signed_certificate(key, "CN=server.local,O=Test,C=GB", "20240101000000", "20990101000000")
	_options = TLSOptions.server(key, certificate)


func port() -> int:
	return _tcp.get_local_port()


func drop() -> void:
	for p: Dictionary in _peers:
		(p["tcp"] as StreamPeerTCP).disconnect_from_host()
	_peers.clear()


func stop() -> void:
	drop()
	_tcp.stop()


func poll() -> void:
	while _tcp.is_connection_available():
		dialled += 1
		var tcp: StreamPeerTCP = _tcp.take_connection()
		var p := {"tcp": tcp, "stream": tcp, "got": ""}
		if _options != null:
			var tls := StreamPeerTLS.new()
			tls.accept_stream(tcp, _options)
			p["stream"] = tls
		_peers.append(p)
	for p: Dictionary in _peers.duplicate():
		if not _serve(p):
			(p["tcp"] as StreamPeerTCP).disconnect_from_host()
			_peers.erase(p)


# False once done with this peer.
func _serve(p: Dictionary) -> bool:
	(p["tcp"] as StreamPeerTCP).poll()
	if (p["tcp"] as StreamPeerTCP).get_status() != StreamPeerTCP.STATUS_CONNECTED:
		return false
	var tls := p["stream"] as StreamPeerTLS
	if tls != null:
		if tls.get_status() in [StreamPeerTLS.STATUS_HANDSHAKING, StreamPeerTLS.STATUS_CONNECTED]:
			tls.poll()
		if tls.get_status() == StreamPeerTLS.STATUS_HANDSHAKING:
			return true
		if tls.get_status() != StreamPeerTLS.STATUS_CONNECTED:
			return false
	var stream: StreamPeer = p["stream"]
	var n: int = stream.get_available_bytes()
	if n <= 0 or p.has("open"):
		return true
	var data: PackedByteArray = stream.get_data(n)[1]
	if p["got"] == "" and not data[0] in range(65, 91):
		return false  # not HTTP: somebody's TLS greeting
	p["got"] += data.get_string_from_ascii()
	if not (p["got"] as String).contains("\r\n\r\n"):
		return true
	var path: String = (p["got"] as String).get_slice(" ", 1)
	served.append(path)
	var headers := {}
	for line: String in (p["got"] as String).split("\r\n"):
		headers[line.get_slice(":", 0).to_lower()] = line.get_slice(":", 1).strip_edges()
	if redirect_to != "" and not headers.has("sec-websocket-key"):
		stream.put_data(("HTTP/1.1 302 Found\r\nLocation: %s\r\nContent-Length: 0\r\nConnection: close\r\n\r\n" % redirect_to).to_ascii_buffer())
		p["got"] = ""
		return true
	if not headers.has("sec-websocket-key"):
		stream.put_data("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_ascii_buffer())
		p["got"] = ""
		return true
	p["open"] = true
	var answer: String = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: %s\r\n" \
			% Marshalls.raw_to_base64((str(headers["sec-websocket-key"]) + GUID).sha1_buffer())
	if headers.has("sec-websocket-protocol"):
		answer += "Sec-WebSocket-Protocol: visionclaw\r\n"
	stream.put_data((answer + "\r\n").to_ascii_buffer())
	if refuse_room != 0 and path.contains("presence"):
		stream.put_data(PackedByteArray([0x88, 2, refuse_room >> 8, refuse_room & 0xff]))
	return true
