# openComposer's relay server: plain OpenVPN, run from the relay folder that
# `opencomposer-server relay-init` writes (mounted at /relay). Controllers enrolled with
# relay_enrol dial it; opencomposer-server shares this container's network to reach them.
FROM alpine:3.21
RUN apk add --no-cache openvpn
VOLUME /relay
EXPOSE 1194/tcp
ENTRYPOINT ["openvpn", "--cd", "/relay", "--config", "server.conf"]
