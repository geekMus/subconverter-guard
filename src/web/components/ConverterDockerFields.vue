<script setup lang="ts">
import { FolderOpen, Globe, Network, Plus, RefreshCw, Trash2 } from "lucide-vue-next";
import { computed } from "vue";
import type { DockerNetworkDetail } from "@shared/types";
import type { DockerFormState } from "../converterDockerForm";
import { randomIpForNetwork } from "../converterDockerForm";
import UiButton from "./ui/UiButton.vue";
import UiCheckbox from "./ui/UiCheckbox.vue";
import UiSelect from "./ui/UiSelect.vue";

const props = withDefaults(
  defineProps<{
    form: DockerFormState;
    networks: string[];
    networkDetails?: DockerNetworkDetail[];
    loading?: boolean;
    defaultNetwork?: string;
    showPorts?: boolean;
    numbered?: boolean;
  }>(),
  { loading: false, defaultNetwork: "", showPorts: true, numbered: false },
);

const emit = defineEmits<{
  refresh: [];
}>();

const networkOptions = computed(() => {
  const names = new Set(
    props.networks.filter((name) => name && name !== "host" && name !== "none"),
  );
  const options = [
    {
      value: "",
      label: props.defaultNetwork
        ? `跟随全局默认（${props.defaultNetwork}）`
        : "跟随全局默认（自动识别）",
    },
  ];
  for (const name of names) {
    options.push({ value: name, label: name });
  }
  if (props.form.network && !names.has(props.form.network)) {
    options.push({ value: props.form.network, label: `${props.form.network}（当前）` });
  }
  return options;
});

const restartOptions = [
  { value: "", label: "未指定（Docker 默认）" },
  { value: "no", label: "no" },
  { value: "on-failure", label: "on-failure" },
  { value: "always", label: "always" },
  { value: "unless-stopped", label: "unless-stopped" },
];

const protocolOptions = [
  { value: "", label: "未指定" },
  { value: "tcp", label: "tcp" },
  { value: "udp", label: "udp" },
];

const selectedNetworkDetail = computed(() => {
  const name = props.form.network || props.defaultNetwork;
  return props.networkDetails?.find((item) => item.name === name) ?? null;
});

const ipHint = computed(() => {
  const name = props.form.network || props.defaultNetwork;
  if (!name || name === "bridge") {
    return "Docker 默认 bridge 网络不支持固定容器 IP，可留空由 Docker 自动分配。";
  }
  const detail = selectedNetworkDetail.value;
  if (detail?.supportsStaticIp && detail.subnet) {
    const gateway = detail.gateway ? ` · 网关 ${detail.gateway}` : "";
    return `子网 ${detail.subnet}${gateway}；可点击「随机生成」选择同网段可用 IPv4，或留空由 Docker 自动分配。`;
  }
  return "当前网络未提供可用的 IPv4 子网，可留空由 Docker 自动分配。";
});

function sectionTitle(step: number, title: string): string {
  return props.numbered ? `${step}. ${title}` : title;
}

function onNetworkChange(value: string) {
  props.form.network = value;
}

function fillRandomIp() {
  const target = props.form.network || props.defaultNetwork;
  const ip = randomIpForNetwork(props.networkDetails, target);
  if (ip) props.form.ipAddress = ip;
}

function addMount() {
  props.form.mounts.push({ source: "", target: "", readOnly: false });
}

function addPort() {
  props.form.ports.push({ hostIp: "", hostPort: "", containerPort: "", protocol: "" });
}
</script>

<template>
  <div class="st-docker-fields">
    <section class="st-form-section st-form-section--violet">
      <header class="st-form-section-head">
        <span class="st-form-section-icon"><Network class="h-3.5 w-3.5" /></span>
        <div class="st-form-section-copy">
          <h3 class="st-form-section-title">{{ sectionTitle(3, "网络与容器") }}</h3>
          <p class="st-form-section-desc">选择容器加入的 Docker 网络、分配同网段容器 IP，并设置重启策略</p>
        </div>
      </header>
      <div class="st-form-section-body">
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-3">
          <div>
            <div class="st-docker-field-head">
              <label class="st-label">挂载网络</label>
              <el-button link class="st-link-btn" :disabled="loading" @click="emit('refresh')">
                <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': loading }" />
                刷新网络列表
              </el-button>
            </div>
            <UiSelect
              :model-value="form.network"
              :options="networkOptions"
              :placeholder="defaultNetwork || '跟随全局默认'"
              aria-label="挂载网络"
              @update:model-value="onNetworkChange"
            />
            <p class="st-hint">留空沿用 Docker 设置中的默认网络或自动识别；实例通过所选网络内的容器 IP 直连。</p>
          </div>
          <div>
            <div class="st-docker-field-head">
              <label class="st-label">容器 IP（IPv4）</label>
              <el-button
                link
                class="st-link-btn"
                :disabled="!selectedNetworkDetail?.supportsStaticIp"
                @click="fillRandomIp"
              >
                <RefreshCw class="h-3 w-3" />
                随机生成
              </el-button>
            </div>
            <el-input v-model="form.ipAddress" class="mono" placeholder="留空由 Docker 自动分配" />
            <p class="st-hint">{{ ipHint }}</p>
          </div>
          <div>
            <div class="st-docker-field-head">
              <label class="st-label">重启策略</label>
            </div>
            <UiSelect
              :model-value="form.restartPolicy"
              :options="restartOptions"
              aria-label="重启策略"
              @update:model-value="form.restartPolicy = $event"
            />
            <p class="st-hint">留空由 Docker 默认处理（不自动重启）；需要随宿主机自动拉起时请手动选择策略。</p>
          </div>
        </div>

        <div v-if="!showPorts" class="st-form-tip">
          <p class="st-hint !mt-0 !mb-0">
            未配置端口映射时不发布宿主机端口：实例加入同一 Docker 网络并通过容器 IP 直连；安装后可在「容器配置」中按需添加端口映射。
          </p>
        </div>
      </div>
    </section>

    <section class="st-form-section st-form-section--amber">
      <header class="st-form-section-head">
        <span class="st-form-section-icon"><FolderOpen class="h-3.5 w-3.5" /></span>
        <div class="st-form-section-copy">
          <h3 class="st-form-section-title">{{ sectionTitle(4, "挂载目录") }}</h3>
          <p class="st-form-section-desc">按需添加宿主机目录或 Docker 命名卷挂载；容器内路径需为绝对路径</p>
        </div>
      </header>
      <div class="st-form-section-body">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <span class="st-form-subblock-title">已配置挂载</span>
            <el-tag class="st-pill">{{ form.mounts.length }}</el-tag>
          </div>
          <UiButton variant="quiet" size="sm" @click="addMount">
            <Plus class="h-3.5 w-3.5" />
            添加挂载
          </UiButton>
        </div>
        <div v-if="form.mounts.length > 0" class="space-y-2">
          <div class="hidden gap-2 sm:grid sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto_auto]">
            <span class="st-label">宿主机路径或卷名</span>
            <span class="st-label">容器内路径（绝对路径）</span>
            <span class="st-label">只读</span>
            <span></span>
          </div>
          <div
            v-for="(mount, index) in form.mounts"
            :key="index"
            class="grid grid-cols-1 items-center gap-2 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto_auto]"
          >
            <div class="min-w-0">
              <label class="st-label mb-1 block text-[11px] sm:hidden">宿主机路径或卷名</label>
              <el-input v-model="mount.source" class="mono" />
            </div>
            <div class="min-w-0">
              <label class="st-label mb-1 block text-[11px] sm:hidden">容器内路径（绝对路径）</label>
              <el-input v-model="mount.target" class="mono" />
            </div>
            <UiCheckbox
              :model-value="mount.readOnly"
              label="只读"
              @update:model-value="mount.readOnly = $event"
            />
            <UiButton
              variant="ghost"
              size="sm"
              icon-only
              title="移除挂载"
              aria-label="移除挂载"
              @click="form.mounts.splice(index, 1)"
            >
              <Trash2 class="h-3.5 w-3.5" />
            </UiButton>
          </div>
          <p class="st-hint !mt-0 !mb-0">
            宿主机路径以 bind 方式挂载，也可填写 Docker 命名卷；容器内路径需为绝对路径。
          </p>
        </div>
        <p v-else class="st-hint !mt-0 !mb-0">
          未配置挂载目录：不挂载宿主机目录或 Docker 命名卷。
        </p>
      </div>
    </section>

    <section v-if="showPorts" class="st-form-section st-form-section--rose">
      <header class="st-form-section-head">
        <span class="st-form-section-icon"><Plus class="h-3.5 w-3.5" /></span>
        <div class="st-form-section-copy">
          <h3 class="st-form-section-title">端口映射</h3>
          <p class="st-form-section-desc">未配置时不发布宿主机端口，仅通过容器网络 IP 直连；需要宿主机或其他网络访问时再添加</p>
        </div>
      </header>
      <div class="st-form-section-body">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <span class="st-form-subblock-title">已配置映射</span>
            <el-tag class="st-pill">{{ form.ports.length }}</el-tag>
          </div>
          <UiButton variant="quiet" size="sm" @click="addPort">
            <Plus class="h-3.5 w-3.5" />
            添加端口
          </UiButton>
        </div>
        <div v-if="form.ports.length > 0" class="space-y-2">
          <div class="hidden gap-2 sm:grid sm:grid-cols-[minmax(0,1fr)_92px_92px_150px_auto]">
            <span class="st-label">宿主机 IP（IPv4 / IPv6）</span>
            <span class="st-label">宿主机端口</span>
            <span class="st-label">容器端口</span>
            <span class="st-label">协议</span>
            <span></span>
          </div>
          <div
            v-for="(port, index) in form.ports"
            :key="index"
            class="grid grid-cols-2 items-end gap-2 sm:grid-cols-[minmax(0,1fr)_92px_92px_150px_auto] sm:items-center"
          >
            <div class="col-span-2 min-w-0 sm:col-span-1">
              <label class="st-label mb-1 block text-[11px] sm:hidden">宿主机 IP（IPv4 / IPv6）</label>
              <el-input v-model="port.hostIp" class="mono" />
            </div>
            <div class="min-w-0">
              <label class="st-label mb-1 block text-[11px] sm:hidden">宿主机端口</label>
              <el-input v-model="port.hostPort" inputmode="numeric" class="mono" />
            </div>
            <div class="min-w-0">
              <label class="st-label mb-1 block text-[11px] sm:hidden">容器端口</label>
              <el-input v-model="port.containerPort" inputmode="numeric" class="mono" />
            </div>
            <div class="min-w-0">
              <label class="st-label mb-1 block text-[11px] sm:hidden">协议</label>
              <UiSelect
                :model-value="port.protocol"
                :options="protocolOptions"
                aria-label="端口协议"
                @update:model-value="port.protocol = $event"
              />
            </div>
            <div class="flex justify-end">
              <UiButton
                variant="ghost"
                size="sm"
                icon-only
                title="移除端口映射"
                aria-label="移除端口映射"
                @click="form.ports.splice(index, 1)"
              >
                <Trash2 class="h-3.5 w-3.5" />
              </UiButton>
            </div>
          </div>
          <p class="st-hint !mt-0 !mb-0">
            宿主机 IP 支持 IPv4 与 IPv6；留空表示不指定宿主机 IP，由 Docker 默认同时监听 IPv4 与 IPv6。宿主机端口留空由 Docker 随机分配；协议留空时默认 tcp。固定端口会对外暴露转换器，请按需限制宿主机 IP 与防火墙。
          </p>
        </div>
        <p v-else class="st-hint !mt-0 !mb-0">
          未配置端口映射：不发布宿主机端口，转换器仅通过容器网络 IP 直接访问。
        </p>
      </div>
    </section>

    <section class="st-form-section st-form-section--cyan">
      <header class="st-form-section-head">
        <span class="st-form-section-icon"><Globe class="h-3.5 w-3.5" /></span>
        <div class="st-form-section-copy">
          <h3 class="st-form-section-title">{{ sectionTitle(5, "DNS 与 Hosts") }}</h3>
          <p class="st-form-section-desc">可选：自定义容器内 DNS 服务器与额外主机映射；不填写则使用 Docker 默认配置</p>
        </div>
      </header>
      <div class="st-form-section-body">
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div>
            <label class="st-label">DNS 服务器（可选）</label>
            <el-input v-model="form.dnsText" type="textarea" :rows="3" class="mono" />
            <p class="st-hint">每行或逗号分隔一个 IPv4 / IPv6 地址，最多 8 个；不填写则不自定义容器 DNS。</p>
          </div>
          <div>
            <label class="st-label">额外 Hosts（可选）</label>
            <el-input v-model="form.extraHostsText" type="textarea" :rows="3" class="mono" />
            <p class="st-hint">每行 host=ip；IP 支持 IPv6，也可使用 Docker 的 host-gateway；不填写则不添加额外 Hosts。</p>
          </div>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.st-docker-fields {
  display: flex;
  flex-direction: column;
  gap: 14px;
}
.st-docker-field-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-height: 26px;
  margin-bottom: 2px;
}
.st-docker-field-head .st-label {
  margin-bottom: 0;
}
</style>
