variable "REGISTRY" {
  default = "ghcr.io/lucky95270"
}

variable "TAG" {
  default = "dev"
}

group "default" {
  targets = ["linux-amd64", "linux-arm64"]
}

target "common" {
  context    = "."
  dockerfile = "deploy/docker/Dockerfile"
  labels = {
    "org.opencontainers.image.title"       = "ai-crt"
    "org.opencontainers.image.description" = "Clean-room remote terminal and file-transfer platform"
    "org.opencontainers.image.source"      = "https://github.com/lucky95270/ai-crt"
    "org.opencontainers.image.licenses"    = "Apache-2.0"
  }
}

target "linux-amd64" {
  inherits   = ["common"]
  platforms  = ["linux/amd64"]
  tags       = ["${REGISTRY}/ai-crt:${TAG}-amd64"]
  cache-from = ["type=gha,scope=linux-amd64"]
  cache-to   = ["type=gha,mode=max,scope=linux-amd64"]
}

target "linux-arm64" {
  inherits   = ["common"]
  platforms  = ["linux/arm64"]
  tags       = ["${REGISTRY}/ai-crt:${TAG}-arm64"]
  cache-from = ["type=gha,scope=linux-arm64"]
  cache-to   = ["type=gha,mode=max,scope=linux-arm64"]
}
