# openComposer's relay server: plain OpenVPN, run from the relay folder that
# `opencomposer-server relay-init` writes (mounted at /relay). Controllers enrolled with
# relay_enrol dial it; opencomposer-server shares this container's network to reach them.
FROM alpine:3.21
# OpenVPN 2.6: controllers' 2.0 clients need net30, which 2.7 servers deprecate (see relay.rs).
RUN apk add --no-cache 'openvpn~2.6' && openvpn --version | head -n 1 | grep -q '^OpenVPN 2\.6\.'
VOLUME /relay
EXPOSE 1194/tcp
ENTRYPOINT ["openvpn", "--cd", "/relay", "--config", "server.conf"]
