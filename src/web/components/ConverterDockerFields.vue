<script setup lang="ts">
import { Plus, RefreshCw, Trash2 } from "lucide-vue-next";
import { computed } from "vue";
import type { DockerFormState } from "../converterDockerForm";
import UiButton from "./ui/UiButton.vue";
import UiCheckbox from "./ui/UiCheckbox.vue";
import UiSelect from "./ui/UiSelect.vue";

const props = withDefaults(
  defineProps<{
    form: DockerFormState;
    networks: string[];
    loading?: boolean;
    defaultNetwork?: string;
  }>(),
  { loading: false, defaultNetwork: "" },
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
  { value: "unless-stopped", label: "unless-stopped（推荐）" },
  { value: "always", label: "always" },
  { value: "on-failure", label: "on-failure" },
  { value: "no", label: "no" },
];

const protocolOptions = [
  { value: "tcp", label: "tcp" },
  { value: "udp", label: "udp" },
];

function addMount() {
  props.form.mounts.push({ source: "", target: "", readOnly: false });
}

function addPort() {
  props.form.ports.push({ hostIp: "", hostPort: "", containerPort: "", protocol: "tcp" });
}
</script>

<template>
  <div class="space-y-4">
    <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
      <div>
        <div class="flex items-center justify-between gap-2">
          <label class="st-label">挂载网络</label>
          <button
            type="button"
            class="inline-flex items-center gap-1 text-[11px] text-ink-3 transition-colors hover:text-ink disabled:opacity-50"
            :disabled="loading"
            @click="emit('refresh')"
          >
            <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': loading }" />
            刷新网络列表
          </button>
        </div>
        <UiSelect
          :model-value="form.network"
          :options="networkOptions"
          :placeholder="defaultNetwork || '跟随全局默认'"
          aria-label="挂载网络"
          @update:model-value="form.network = $event"
        />
        <p class="st-hint">留空沿用 Docker 设置中的默认网络；实例通过所选网络内的容器 IP 直连。</p>
      </div>
      <div>
        <label class="st-label">重启策略</label>
        <UiSelect
          :model-value="form.restartPolicy"
          :options="restartOptions"
          aria-label="重启策略"
          @update:model-value="form.restartPolicy = $event"
        />
        <p class="st-hint">容器异常退出或宿主机重启后的自动拉起策略。</p>
      </div>
    </div>

    <div class="rounded-card border border-line bg-soft p-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="text-xs font-medium text-ink">挂载目录</span>
          <span class="st-pill">{{ form.mounts.length }}</span>
        </div>
        <UiButton variant="quiet" size="sm" @click="addMount">
          <Plus class="h-3.5 w-3.5" />
          添加挂载
        </UiButton>
      </div>
      <div v-if="form.mounts.length > 0" class="mt-3 space-y-2">
        <div
          v-for="(mount, index) in form.mounts"
          :key="index"
          class="grid grid-cols-1 items-center gap-2 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto_auto]"
        >
          <input
            v-model="mount.source"
            type="text"
            class="field mono !text-[11px]"
            placeholder="宿主机路径或卷名，如 /srv/conf"
          />
          <input
            v-model="mount.target"
            type="text"
            class="field mono !text-[11px]"
            placeholder="容器内路径，如 /etc/subconverter"
          />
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
      </div>
      <p v-else class="st-hint !mt-2 !mb-0">
        宿主机路径会以 bind 方式挂载；也可填写 Docker 命名卷（如 subgate-conf）。容器内路径需为绝对路径。
      </p>
    </div>

    <div class="rounded-card border border-line bg-soft p-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="text-xs font-medium text-ink">端口映射</span>
          <span class="st-pill">{{ form.ports.length }}</span>
        </div>
        <UiButton variant="quiet" size="sm" @click="addPort">
          <Plus class="h-3.5 w-3.5" />
          添加端口
        </UiButton>
      </div>
      <div v-if="form.ports.length > 0" class="mt-3 space-y-2">
        <div
          v-for="(port, index) in form.ports"
          :key="index"
          class="grid grid-cols-2 items-center gap-2 sm:grid-cols-[minmax(0,1fr)_92px_92px_84px_auto]"
        >
          <input
            v-model="port.hostIp"
            type="text"
            class="field mono !text-[11px]"
            placeholder="宿主机 IP（可选）"
          />
          <input
            v-model="port.hostPort"
            type="text"
            inputmode="numeric"
            class="field mono !text-[11px]"
            placeholder="宿主端口"
          />
          <input
            v-model="port.containerPort"
            type="text"
            inputmode="numeric"
            class="field mono !text-[11px]"
            placeholder="容器端口"
          />
          <UiSelect
            :model-value="port.protocol"
            :options="protocolOptions"
            aria-label="端口协议"
            @update:model-value="port.protocol = $event"
          />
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
      <p v-else class="st-hint !mt-2 !mb-0">
        仅发布给宿主机或其他网络访问时填写；subgate 默认通过容器网络 IP 直连，无需发布宿主机端口。宿主机端口留空由 Docker 随机分配。
      </p>
      <p v-if="form.ports.length > 0" class="st-hint !mb-0">
        宿主机端口留空由 Docker 随机分配；固定端口会对外暴露转换器，请按需限制宿主机 IP 与防火墙。
      </p>
    </div>

    <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
      <div>
        <label class="st-label">DNS 服务器（可选）</label>
        <textarea
          v-model="form.dnsText"
          rows="3"
          class="field mono !text-[11px]"
          placeholder="1.1.1.1&#10;2606:4700:4700::1111"
        />
        <p class="st-hint">每行或逗号分隔一个 IPv4 / IPv6 地址，最多 8 个。</p>
      </div>
      <div>
        <label class="st-label">额外 Hosts（可选）</label>
        <textarea
          v-model="form.extraHostsText"
          rows="3"
          class="field mono !text-[11px]"
          placeholder="host.docker.internal=host-gateway"
        />
        <p class="st-hint">每行 host=ip；IP 支持 IPv6，也可使用 Docker 的 host-gateway。</p>
      </div>
    </div>
  </div>
</template>
