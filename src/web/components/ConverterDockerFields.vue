<script setup lang="ts">
import { t } from "@shared/i18n";
import { FolderOpen, Globe, Network, Plus, RefreshCw, Trash2 } from "lucide-vue-next";
import { computed } from "vue";
import type { DockerNetworkDetail } from "@shared/types";
import type { DockerFormErrors, DockerFormState } from "../converterDockerForm";
import UiButton from "./ui/UiButton.vue";
import UiCheckbox from "./ui/UiCheckbox.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiTextarea from "./ui/UiTextarea.vue";

const props = withDefaults(
  defineProps<{
    form: DockerFormState;
    networks: string[];
    networkDetails?: DockerNetworkDetail[];
    loading?: boolean;
    defaultNetwork?: string;
    showPorts?: boolean;
    numbered?: boolean;
    errors?: DockerFormErrors;
  }>(),
  { loading: false, defaultNetwork: "", showPorts: true, numbered: false, errors: () => ({}) },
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
        ? t("自动识别（{network}）", { network: props.defaultNetwork })
        : t("自动识别（默认）"),
    },
  ];
  for (const name of names) {
    options.push({ value: name, label: name });
  }
  if (props.form.network && !names.has(props.form.network)) {
    options.push({
      value: props.form.network,
      label: t("{network}（当前）", { network: props.form.network }),
    });
  }
  return options;
});

const restartOptions = computed(() => [
  { value: "", label: t("未指定（Docker 默认）") },
  { value: "no", label: "no" },
  { value: "on-failure", label: "on-failure" },
  { value: "always", label: "always" },
  { value: "unless-stopped", label: "unless-stopped" },
]);

const protocolOptions = computed(() => [
  { value: "", label: t("未指定") },
  { value: "tcp", label: "tcp" },
  { value: "udp", label: "udp" },
]);

const selectedNetworkDetail = computed(() => {
  const name = props.form.network || props.defaultNetwork;
  return props.networkDetails?.find((item) => item.name === name) ?? null;
});

const ipHint = computed(() => {
  const name = props.form.network || props.defaultNetwork;
  if (!name || name === "bridge") {
    return t("Docker 默认的 bridge 网络不支持固定容器 IP，留空会由 Docker 自动分配。");
  }
  const detail = selectedNetworkDetail.value;
  if (detail?.supportsStaticIp && detail.subnet) {
    const gateway = detail.gateway
      ? t(" · 网关 {gateway}", { gateway: detail.gateway })
      : "";
    return t("子网 {subnet}{gateway}；留空由 Docker 自动分配，填写时请自行指定同网段静态 IPv4。", {
      subnet: detail.subnet,
      gateway,
    });
  }
  return t("当前网络未提供可用的 IPv4 子网，可留空由 Docker 自动分配。");
});

function sectionTitle(step: number, title: string): string {
  return props.numbered ? `${step}. ${title}` : title;
}

function onNetworkChange(value: string) {
  props.form.network = value;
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
          <h3 class="st-form-section-title">{{ sectionTitle(3, t("网络与容器")) }}</h3>
          <p class="st-form-section-desc">{{ t("选择 Docker 网络、容器 IP 与重启策略") }}</p>
        </div>
      </header>
      <div class="st-form-section-body">
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-3">
          <div>
            <div class="st-docker-field-head">
              <label class="st-label">{{ t("挂载网络") }}</label>
              <el-button link class="st-link-btn" :disabled="loading" @click="emit('refresh')">
                <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': loading }" />
                {{ t("刷新网络列表") }}
              </el-button>
            </div>
            <UiSelect
              :model-value="form.network"
              :options="networkOptions"
              :placeholder="defaultNetwork ? t('自动识别（{network}）', { network: defaultNetwork }) : t('自动识别（默认）')"
              :aria-label="t('挂载网络')"
              :class="{ 'st-field-invalid': Boolean(errors.network) }"
              :aria-invalid="Boolean(errors.network)"
              @update:model-value="onNetworkChange"
            />
            <p v-if="errors.network" class="st-field-error" role="alert">{{ errors.network }}</p>
            <p v-else class="st-hint">{{ t("留空自动识别当前容器网络；实例通过所选网络内的容器 IP 直连。") }}</p>
          </div>
          <div>
            <div class="st-docker-field-head">
              <label class="st-label">{{ t("容器 IP（IPv4）") }}</label>
            </div>
            <el-input
              v-model="form.ipAddress"
              :aria-label="t('容器 IP（IPv4）')"
              class="mono"
              :class="{ 'st-field-invalid': Boolean(errors.ipAddress) }"
              :aria-invalid="Boolean(errors.ipAddress)"
              :placeholder="t('留空由 Docker 自动分配')"
            />
            <p v-if="errors.ipAddress" class="st-field-error" role="alert">{{ errors.ipAddress }}</p>
            <p v-else class="st-hint">{{ ipHint }}</p>
          </div>
          <div>
            <div class="st-docker-field-head">
              <label class="st-label">{{ t("重启策略") }}</label>
            </div>
            <UiSelect
              :model-value="form.restartPolicy"
              :options="restartOptions"
              :aria-label="t('重启策略')"
              :class="{ 'st-field-invalid': Boolean(errors.restartPolicy) }"
              :aria-invalid="Boolean(errors.restartPolicy)"
              @update:model-value="form.restartPolicy = $event"
            />
            <p v-if="errors.restartPolicy" class="st-field-error" role="alert">{{ errors.restartPolicy }}</p>
            <p v-else class="st-hint">{{ t("留空时按 Docker 默认策略处理（不自动重启）；需要随宿主机自动启动时再选择。") }}</p>
          </div>
        </div>

        <div v-if="!showPorts" class="st-form-tip">
          <p class="st-hint !mt-0 !mb-0">
            {{ t("容器端口只在容器内监听，不会映射到宿主机，也不会自动分配随机端口；需要对外访问时，请在安装后到「容器配置」添加端口映射。") }}
          </p>
        </div>
      </div>
    </section>

    <section class="st-form-section st-form-section--amber">
      <header class="st-form-section-head">
        <span class="st-form-section-icon"><FolderOpen class="h-3.5 w-3.5" /></span>
        <div class="st-form-section-copy">
          <h3 class="st-form-section-title">{{ sectionTitle(4, t("挂载目录")) }}</h3>
          <p class="st-form-section-desc">{{ t("同时填写宿主机路径和容器内路径才会挂载；留空不会创建匿名卷") }}</p>
        </div>
      </header>
      <div class="st-form-section-body">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <span class="st-form-subblock-title">{{ t("已配置挂载") }}</span>
            <el-tag class="st-pill">{{ form.mounts.length }}</el-tag>
          </div>
          <UiButton variant="quiet" size="sm" @click="addMount">
            <Plus class="h-3.5 w-3.5" />
            {{ t("添加挂载") }}
          </UiButton>
        </div>
        <p v-if="errors.mounts" class="st-field-error" role="alert">{{ errors.mounts }}</p>
        <div v-if="form.mounts.length > 0" class="space-y-2">
          <div class="hidden gap-2 sm:grid sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto_auto]">
            <span class="st-label st-label--required">{{ t("宿主机路径或卷名") }}</span>
            <span class="st-label st-label--required">{{ t("容器内路径（绝对路径）") }}</span>
            <span class="st-label">{{ t("只读") }}</span>
            <span></span>
          </div>
          <div
            v-for="(mount, index) in form.mounts"
            :key="index"
            class="grid grid-cols-1 items-start gap-2 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto_auto]"
          >
            <div class="min-w-0">
              <label class="st-label st-label--required mb-1 block text-[11px] sm:hidden">{{ t("宿主机路径或卷名") }}</label>
              <el-input
                v-model="mount.source"
                :aria-label="t('宿主机路径或卷名')"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(errors[`mount.${index}.source`]) }"
                :aria-invalid="Boolean(errors[`mount.${index}.source`])"
              />
              <p v-if="errors[`mount.${index}.source`]" class="st-field-error" role="alert">
                {{ errors[`mount.${index}.source`] }}
              </p>
            </div>
            <div class="min-w-0">
              <label class="st-label st-label--required mb-1 block text-[11px] sm:hidden">{{ t("容器内路径（绝对路径）") }}</label>
              <el-input
                v-model="mount.target"
                :aria-label="t('容器内路径（绝对路径）')"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(errors[`mount.${index}.target`]) }"
                :aria-invalid="Boolean(errors[`mount.${index}.target`])"
              />
              <p v-if="errors[`mount.${index}.target`]" class="st-field-error" role="alert">
                {{ errors[`mount.${index}.target`] }}
              </p>
            </div>
            <UiCheckbox
              class="sm:mt-1"
              :model-value="mount.readOnly"
              :label="t('只读')"
              @update:model-value="mount.readOnly = $event"
            />
            <UiButton
              class="sm:mt-0.5"
              variant="ghost"
              size="sm"
              :title="t('移除挂载')"
              :aria-label="t('移除挂载')"
              @click="form.mounts.splice(index, 1)"
            >
              <Trash2 class="h-3.5 w-3.5" />
              <span>{{ t("移除") }}</span>
            </UiButton>
          </div>
          <p class="st-hint !mt-0 !mb-0">
            {{ t("宿主机路径支持目录或 Docker 命名卷，容器内路径需为绝对路径。") }}
          </p>
        </div>
        <p v-else class="st-hint !mt-0 !mb-0">{{ t("未配置挂载目录，也不会自动创建匿名卷。") }}</p>
      </div>
    </section>

    <section v-if="showPorts" class="st-form-section st-form-section--rose">
      <header class="st-form-section-head">
        <span class="st-form-section-icon"><Plus class="h-3.5 w-3.5" /></span>
        <div class="st-form-section-copy">
          <h3 class="st-form-section-title">{{ t("端口声明与映射") }}</h3>
          <p class="st-form-section-desc">{{ t("需要同时填写宿主机 IP 和端口才会映射，不会自动分配随机端口") }}</p>
        </div>
      </header>
      <div class="st-form-section-body">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <span class="st-form-subblock-title">{{ t("已配置映射") }}</span>
            <el-tag class="st-pill">{{ form.ports.length }}</el-tag>
          </div>
          <UiButton variant="quiet" size="sm" @click="addPort">
            <Plus class="h-3.5 w-3.5" />
            {{ t("添加端口") }}
          </UiButton>
        </div>
        <p v-if="errors.ports" class="st-field-error" role="alert">{{ errors.ports }}</p>
        <div v-if="form.ports.length > 0" class="space-y-2">
          <div class="hidden gap-2 sm:grid sm:grid-cols-[minmax(0,1fr)_92px_92px_150px_auto]">
            <span class="st-label">{{ t("宿主机 IP（IPv4 / IPv6）") }}</span>
            <span class="st-label">{{ t("宿主机端口") }}</span>
            <span class="st-label st-label--required">{{ t("容器端口") }}</span>
            <span class="st-label">{{ t("协议") }}</span>
            <span></span>
          </div>
          <div
            v-for="(port, index) in form.ports"
            :key="index"
            class="grid grid-cols-2 items-start gap-2 sm:grid-cols-[minmax(0,1fr)_92px_92px_150px_auto]"
          >
            <div class="col-span-2 min-w-0 sm:col-span-1">
              <label class="st-label mb-1 block text-[11px] sm:hidden">{{ t("宿主机 IP（IPv4 / IPv6）") }}</label>
              <el-input
                v-model="port.hostIp"
                :aria-label="t('宿主机 IP（IPv4 / IPv6）')"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(errors[`port.${index}.hostIp`]) }"
                :aria-invalid="Boolean(errors[`port.${index}.hostIp`])"
              />
              <p v-if="errors[`port.${index}.hostIp`]" class="st-field-error" role="alert">
                {{ errors[`port.${index}.hostIp`] }}
              </p>
            </div>
            <div class="min-w-0">
              <label class="st-label mb-1 block text-[11px] sm:hidden">{{ t("宿主机端口") }}</label>
              <el-input
                v-model="port.hostPort"
                :aria-label="t('宿主机端口')"
                inputmode="numeric"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(errors[`port.${index}.hostPort`]) }"
                :aria-invalid="Boolean(errors[`port.${index}.hostPort`])"
              />
              <p v-if="errors[`port.${index}.hostPort`]" class="st-field-error" role="alert">
                {{ errors[`port.${index}.hostPort`] }}
              </p>
            </div>
            <div class="min-w-0">
              <label class="st-label st-label--required mb-1 block text-[11px] sm:hidden">{{ t("容器端口") }}</label>
              <el-input
                v-model="port.containerPort"
                :aria-label="t('容器端口')"
                inputmode="numeric"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(errors[`port.${index}.containerPort`]) }"
                :aria-invalid="Boolean(errors[`port.${index}.containerPort`])"
              />
              <p v-if="errors[`port.${index}.containerPort`]" class="st-field-error" role="alert">
                {{ errors[`port.${index}.containerPort`] }}
              </p>
            </div>
            <div class="min-w-0">
              <label class="st-label mb-1 block text-[11px] sm:hidden">{{ t("协议") }}</label>
              <UiSelect
                :model-value="port.protocol"
                :options="protocolOptions"
                :aria-label="t('端口协议')"
                :class="{ 'st-field-invalid': Boolean(errors[`port.${index}.protocol`]) }"
                :aria-invalid="Boolean(errors[`port.${index}.protocol`])"
                @update:model-value="port.protocol = $event"
              />
              <p v-if="errors[`port.${index}.protocol`]" class="st-field-error" role="alert">
                {{ errors[`port.${index}.protocol`] }}
              </p>
            </div>
            <div class="col-span-2 flex justify-end sm:col-span-1">
              <UiButton
                variant="ghost"
                size="sm"
                :title="t('移除端口映射')"
                :aria-label="t('移除端口映射')"
                @click="form.ports.splice(index, 1)"
              >
                <Trash2 class="h-3.5 w-3.5" />
                <span>{{ t("移除") }}</span>
              </UiButton>
            </div>
          </div>
          <p class="st-hint !mt-0 !mb-0">
            {{ t("留空宿主机 IP 与端口不建立映射；协议留空默认 TCP，映射到宿主机后请注意限制来源。") }}
          </p>
        </div>
        <p v-else class="st-hint !mt-0 !mb-0">{{ t("未配置端口映射，仅声明容器端口。") }}</p>
      </div>
    </section>

    <section class="st-form-section st-form-section--cyan">
      <header class="st-form-section-head">
        <span class="st-form-section-icon"><Globe class="h-3.5 w-3.5" /></span>
        <div class="st-form-section-copy">
          <h3 class="st-form-section-title">{{ sectionTitle(5, t("DNS 与 Hosts")) }}</h3>
          <p class="st-form-section-desc">{{ t("自定义容器内 DNS 与额外主机映射") }}</p>
        </div>
      </header>
      <div class="st-form-section-body">
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div class="min-w-0">
            <label class="st-label">{{ t("DNS 服务器") }}</label>
            <UiTextarea
              v-model="form.dnsText"
              :placeholder="t('例如 1.1.1.1')"
              :aria-label="t('DNS 服务器')"
              :class="{ 'st-field-invalid': Boolean(errors.dns) }"
              :aria-invalid="Boolean(errors.dns)"
            />
            <p v-if="errors.dns" class="st-field-error" role="alert">{{ errors.dns }}</p>
            <p v-else class="st-hint">{{ t("每行或逗号分隔一个 IPv4 / IPv6 地址，最多 8 个；留空使用 Docker 默认 DNS。") }}</p>
          </div>
          <div class="min-w-0">
            <label class="st-label">{{ t("额外 Hosts") }}</label>
            <UiTextarea
              v-model="form.extraHostsText"
              :placeholder="t('例如 api.local=192.168.1.10')"
              :aria-label="t('额外 Hosts')"
              :class="{ 'st-field-invalid': Boolean(errors.extraHosts) }"
              :aria-invalid="Boolean(errors.extraHosts)"
            />
            <p v-if="errors.extraHosts" class="st-field-error" role="alert">{{ errors.extraHosts }}</p>
            <p v-else class="st-hint">{{ t("每行一项，格式为「主机名=IP」；支持 IPv4、IPv6 或 host-gateway（指向宿主机）。") }}</p>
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
