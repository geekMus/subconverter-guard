import type { DockerContainerConfig, DockerMountConfig, DockerPortMappingConfig } from "@shared/types";

export interface DockerPortFormRow {
  hostIp: string;
  hostPort: string;
  containerPort: string;
  protocol: string;
}

export interface DockerFormState {
  network: string;
  restartPolicy: string;
  mounts: DockerMountConfig[];
  ports: DockerPortFormRow[];
  dnsText: string;
  extraHostsText: string;
}

export const DEFAULT_DOCKER_RESTART_POLICY = "unless-stopped";

export function emptyDockerForm(): DockerFormState {
  return {
    network: "",
    restartPolicy: DEFAULT_DOCKER_RESTART_POLICY,
    mounts: [],
    ports: [],
    dnsText: "",
    extraHostsText: "",
  };
}

export function dockerFormFromConfig(cfg?: Partial<DockerContainerConfig> | null): DockerFormState {
  return {
    network: cfg?.network ?? "",
    restartPolicy: cfg?.restartPolicy || DEFAULT_DOCKER_RESTART_POLICY,
    mounts: (cfg?.mounts ?? []).map((mount) => ({
      source: mount.source,
      target: mount.target,
      readOnly: !!mount.readOnly,
    })),
    ports: (cfg?.ports ?? []).map((port) => ({
      hostIp: port.hostIp ?? "",
      hostPort: port.hostPort != null ? String(port.hostPort) : "",
      containerPort: port.containerPort ? String(port.containerPort) : "",
      protocol: port.protocol || "tcp",
    })),
    dnsText: (cfg?.dns ?? []).join("\n"),
    extraHostsText: (cfg?.extraHosts ?? []).map((host) => `${host.host}=${host.ip}`).join("\n"),
  };
}

export function dockerFormToConfig(form: DockerFormState): DockerContainerConfig {
  const network = form.network.trim();
  const restartPolicy = form.restartPolicy.trim() || DEFAULT_DOCKER_RESTART_POLICY;
  const mounts: DockerMountConfig[] = [];
  form.mounts.forEach((row, index) => {
    const source = row.source.trim();
    const target = row.target.trim();
    if (!source && !target) return;
    if (!source) throw new Error(`挂载 #${index + 1} 缺少宿主机路径或卷名`);
    if (!target) throw new Error(`挂载 #${index + 1} 缺少容器内路径`);
    mounts.push({ source, target, readOnly: !!row.readOnly });
  });
  const ports: DockerPortMappingConfig[] = [];
  form.ports.forEach((row, index) => {
    const containerRaw = row.containerPort.trim();
    const hostRaw = row.hostPort.trim();
    const hostIp = row.hostIp.trim();
    if (!containerRaw && !hostRaw && !hostIp) return;
    const containerPort = Number(containerRaw);
    if (!Number.isInteger(containerPort) || containerPort < 1 || containerPort > 65535) {
      throw new Error(`端口映射 #${index + 1} 的容器端口需为 1–65535`);
    }
    let hostPort: number | null = null;
    if (hostRaw) {
      const parsed = Number(hostRaw);
      if (!Number.isInteger(parsed) || parsed < 1 || parsed > 65535) {
        throw new Error(`端口映射 #${index + 1} 的宿主机端口需为 1–65535（留空为随机端口）`);
      }
      hostPort = parsed;
    }
    ports.push({
      hostIp,
      hostPort,
      containerPort,
      protocol: (row.protocol || "tcp").trim().toLowerCase(),
    });
  });
  const dns = form.dnsText
    .split(/[\s,，]+/)
    .map((item) => item.trim())
    .filter(Boolean);
  const extraHosts: DockerContainerConfig["extraHosts"] = [];
  form.extraHostsText.split(/\r?\n/).forEach((line, index) => {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) return;
    const pos = trimmed.indexOf("=");
    if (pos <= 0 || pos === trimmed.length - 1) {
      throw new Error(`额外 Hosts 第 ${index + 1} 行格式应为 host=ip`);
    }
    extraHosts.push({ host: trimmed.slice(0, pos).trim(), ip: trimmed.slice(pos + 1).trim() });
  });
  return { network, mounts, ports, dns, extraHosts, restartPolicy };
}
