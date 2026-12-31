# Raw Kubernetes deployment

Create the gateway token secret first:

```bash
kubectl create namespace ai-crt
kubectl -n ai-crt create secret generic ai-crt-auth \
  --from-literal=token="$(openssl rand -base64 48)"
kubectl -n ai-crt apply -k deploy/k8s/base
```

Expose the service through an ingress controller or service mesh that terminates
TLS and supports WebSocket upgrades. For configurable environments and upgrades,
use `deploy/helm/ai-crt` instead.
