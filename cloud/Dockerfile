# syntax=docker/dockerfile:1.7

FROM --platform=$BUILDPLATFORM golang:1.26-alpine AS builder

WORKDIR /src

COPY go.mod go.sum ./
RUN go mod download

COPY . .

ARG TARGETOS=linux
ARG TARGETARCH=amd64
ARG VERSION=0.1.0

RUN CGO_ENABLED=0 GOOS=${TARGETOS} GOARCH=${TARGETARCH} \
    go build -trimpath \
    -ldflags="-s -w -X github.com/pixelhaven/qrybase/cloud/internal/version.Version=${VERSION}" \
    -o /out/qrybase-cloud ./cmd/qrybase-cloud

FROM gcr.io/distroless/static-debian12:nonroot

LABEL org.opencontainers.image.title="qrybase-cloud" \
      org.opencontainers.image.description="QryBase open-source zero-knowledge sync & account server" \
      org.opencontainers.image.source="https://github.com/Pixel-Haven/QryBase" \
      org.opencontainers.image.licenses="Apache-2.0"

COPY --from=builder /out/qrybase-cloud /qrybase-cloud

EXPOSE 8080

HEALTHCHECK --interval=15s --timeout=3s --start-period=10s --retries=3 \
  CMD ["/qrybase-cloud", "healthcheck"]

ENTRYPOINT ["/qrybase-cloud"]
CMD ["serve"]
