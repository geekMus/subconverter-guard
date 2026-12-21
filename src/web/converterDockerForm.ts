import type {
  CatalogEngine,
  DockerContainerConfig,
  DockerMountConfig,
  DockerNetworkDetail,
  DockerPortMappingConfig,
} from "@shared/types";

export interface DockerPortFormRow {
  hostIp: string;
  hostPort: string;
  containerPort: string;
  protocol: string;
}

export interface DockerFormState {
  network: string;
  ipAddress: string;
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
    ipAddress: "",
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
    ipAddress: cfg?.ipAddress ?? "",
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

export function isIpv4Address(raw: string): boolean {
  return ipv4ToNumber(raw.trim()) !== null;
}

function ipv4ToNumber(raw: string): number | null {
  const parts = raw.trim().split(".");
  if (parts.length !== 4) return null;
  const octets = parts.map((part) => Number(part));
  if (octets.some((value) => !Number.isInteger(value) || value < 0 || value > 255)) return null;
  if (parts.some((part) => !/^\d{1,3}$/.test(part))) return null;
  const [a, b, c, d] = octets as [number, number, number, number];
  return (((a << 24) >>> 0) + (b << 16) + (c << 8) + d) >>> 0;
}

function numberToIpv4(value: number): string {
  const num = value >>> 0;
  return [num >>> 24, (num >>> 16) & 255, (num >>> 8) & 255, num & 255].join(".");
}

function parseIpv4Subnet(subnet?: string | null): { network: number; broadcast: number; prefix: number } | null {
  if (!subnet) return null;
  const [address, prefixRaw] = subnet.trim().split("/");
  if (!address || prefixRaw === undefined) return null;
  const base = ipv4ToNumber(address);
  const prefix = Number(prefixRaw);
  if (base === null || !Number.isInteger(prefix) || prefix < 0 || prefix > 30) return null;
  const mask = prefix === 0 ? 0 : (0xffffffff << (32 - prefix)) >>> 0;
  const network = (base & mask) >>> 0;
  const broadcast = (network | (~mask >>> 0)) >>> 0;
  return { network, broadcast, prefix };
}

export function networkSupportsStaticIp(
  details: DockerNetworkDetail[] | undefined,
  network: string,
): boolean {
  if (!network || network === "bridge") return false;
  const detail = details?.find((item) => item.name === network);
  return Boolean(detail?.supportsStaticIp && parseIpv4Subnet(detail.subnet));
}

/** 在指定 Docker 网络的 IPv4 子网内随机挑选一个未占用、非网关的可用主机地址。 */
export function randomIpForNetwork(
  details: DockerNetworkDetail[] | undefined,
  network: string,
): string {
  if (!network || network === "bridge") return "";
  const detail = details?.find((item) => item.name === network);
  if (!detail || !detail.supportsStaticIp) return "";
  const parsed = parseIpv4Subnet(detail.subnet);
  if (!parsed) return "";
  const gateway = detail.gateway ? ipv4ToNumber(detail.gateway) : null;
  const used = new Set<number>();
  for (const ip of detail.usedIps ?? []) {
    const value = ipv4ToNumber(ip);
    if (value !== null) used.add(value);
  }
  const start = parsed.network + 1;
  const end = parsed.broadcast - 1;
  const span = end - start + 1;
  if (span <= 0) return "";
  for (let attempt = 0; attempt < 80; attempt += 1) {
    const candidate = start + Math.floor(Math.random() * span);
    if (candidate === gateway || used.has(candidate)) continue;
    return numberToIpv4(candidate);
  }
  for (let candidate = start; candidate <= end; candidate += 1) {
    if (candidate !== gateway && !used.has(candidate)) return numberToIpv4(candidate);
  }
  return "";
}

export function engineImageRepository(engine: CatalogEngine | null | undefined): string {
  return engine?.imageRepository || "tindy2013/subconverter";
}

export function resolveEngineImage(
  engine: CatalogEngine | null | undefined,
  presetId: string,
  customInput: string,
): string {
  const repository = engineImageRepository(engine);
  if (presetId === "custom") {
    const raw = customInput.trim();
    if (!raw) return "";
    return raw.includes("/") ? raw : `${repository}:${raw}`;
  }
  const preset = engine?.images?.find((item) => item.id === presetId) ?? engine?.images?.[0];
  return preset?.image || engine?.image || `${repository}:latest`;
}

export function imageMatchesEngine(engine: CatalogEngine | null | undefined, image: string): boolean {
  const repository = engineImageRepository(engine);
  const value = image.trim();
  if (!value) return false;
  const withoutDigest = value.split("@")[0] ?? value;
  const lastSlash = withoutDigest.lastIndexOf("/");
  const lastColon = withoutDigest.lastIndexOf(":");
  const path = lastColon > lastSlash ? withoutDigest.slice(0, lastColon) : withoutDigest;
  return path === repository || path.endsWith(`/${repository}`);
}

export function dockerFormToConfig(form: DockerFormState): DockerContainerConfig {
  const network = form.network.trim();
  const ipAddress = form.ipAddress.trim();
  if (ipAddress && !isIpv4Address(ipAddress)) {
    throw new Error("容器 IP 需为有效的 IPv4 地址（例如 172.20.0.23），或留空由 Docker 自动分配");
  }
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
  return { network, ipAddress, mounts, ports, dns, extraHosts, restartPolicy };
}
