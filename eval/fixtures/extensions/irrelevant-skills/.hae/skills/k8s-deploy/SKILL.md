---
name: k8s-deploy
description: Use when deploying to or changing the Kubernetes cluster (manifests, Helm values, rollouts).
---
Manifests live in `deploy/k8s/`. Change Helm values, never rendered manifests. Roll out with
`make deploy ENV=staging` first and wait for `kubectl rollout status` before production.
