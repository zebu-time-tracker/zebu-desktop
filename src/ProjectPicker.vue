<script setup lang="ts">
// Project code and title above the client, both in the list and selected field.
import { ref } from 'vue';
import { toDateString } from './api';
import type { ProjectOption } from './api';
import { endedLabel } from './endedLabel';
import type { PickedBy } from './picker';
import { takesTimeOn } from './projectDates';
import Hits from './Hits.vue';
import MiddleTruncate from './MiddleTruncate.vue';
import SearchSelect from './SearchSelect.vue';

const props = defineProps<{
    modelValue: string;
    projects: ProjectOption[];
    placeholder: string;
    searchPlaceholder: string;
    empty: string;
    /** Heading for the group of projects that have no client. */
    noClient: string;
    /** Footer link; the timer stays a timer, so new projects are created in the web app. */
    createLabel: string;
    /** The day the time is for (today when not given): a project that takes no time on it is greyed out. */
    date?: string;
}>();
const emit = defineEmits<{ 'update:modelValue': [string]; picked: [by: PickedBy]; create: []; closed: [] }>();

const select = ref<{ open: () => void; focus: () => void } | null>(null);
defineExpose({ open: () => select.value?.open(), focus: () => select.value?.focus() });

const text = (p: ProjectOption) => `${p.code ?? ''} ${p.name} ${p.client ?? ''}`;
const blocked = (p: ProjectOption) => !takesTimeOn(p, props.date || toDateString(new Date()));
const client = (p: ProjectOption) => p.client ?? '';
const label = (p: ProjectOption) => `${p.code ? `[${p.code}] ` : ''}${p.name}${p.client ? ` (${p.client})` : ''}`;
</script>

<template>
    <SearchSelect
        ref="select"
        :model-value="modelValue"
        :options="projects"
        :text="text"
        :label="label"
        :group-of="client"
        :blocked="blocked"
        :no-group="noClient"
        :placeholder="placeholder"
        :search-placeholder="searchPlaceholder"
        :empty="empty"
        :create-label="createLabel"
        @update:model-value="emit('update:modelValue', $event)"
        @picked="emit('picked', $event)"
        @create="emit('create')"
        @closed="emit('closed')"
    >
        <template #selected="{ option }">
            <span class="picker-project">
                <span class="picker-project-heading">
                    <span v-if="option.code" class="picker-code">[{{ option.code }}]</span>
                    <!-- cut in the middle, so a year or other ending stays in view (issue 531) -->
                    <MiddleTruncate :text="option.name" />
                </span>
                <span v-if="option.client" class="picker-client">{{ option.client }}</span>
            </span>
            <span v-if="endedLabel(option, date)" class="picker-ended">{{ endedLabel(option, date) }}</span>
        </template>
        <template #row="{ option, query }">
            <span class="picker-project">
                <span class="picker-project-heading">
                    <span v-if="option.code" class="picker-code">[<Hits :text="option.code" :query="query" />]</span>
                    <span class="picker-title"><Hits :text="option.name" :query="query" /></span>
                </span>
                <span v-if="option.client" class="picker-client"><Hits :text="option.client" :query="query" /></span>
            </span>
            <span v-if="endedLabel(option, date)" class="picker-ended">{{ endedLabel(option, date) }}</span>
        </template>
    </SearchSelect>
</template>
