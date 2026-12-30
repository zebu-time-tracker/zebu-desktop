<script setup lang="ts">
// The Focus rules, as a list to manage (board #628). A rule is made in the
// Insights window, where the site or app it is about was recorded; they pile
// up, one per place ever assigned, so this is where they are searched, sorted
// and changed or dropped several at a time. Settings.vue shows it in place of
// the Focus pane, as a sheet would be, and owns the rules themselves.
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import ProjectPicker from './ProjectPicker.vue';
import SearchSelect from './SearchSelect.vue';
import type { ProjectOption } from './api';
import { filterRules, narrowRules, orderRules, ruleIdentity, rulePlace, type FocusRule, type RuleSort } from './focusRules';

const props = defineProps<{ rules: FocusRule[]; projects: ProjectOption[] }>();
const emit = defineEmits<{ assign: [rules: FocusRule[], projectId: string]; remove: [rules: FocusRule[]]; close: [] }>();

const { t } = useI18n();

const query = ref('');
const sort = ref<RuleSort>({ by: 'place', desc: false });
/** The rows ticked, by the rule's identity, so a selection survives a re-sort. */
const selected = ref<Set<string>>(new Set());

const idOf = (rule: FocusRule) => ruleIdentity(rule.app, rule.key);
const projectName = (id: string) => props.projects.find((p) => p.id === id)?.name ?? '';
/** The two filters: one app's rules, one project's, or both. Empty is all of them. */
const onlyApp = ref('');
const onlyProject = ref('');
const sorted = (names: string[]) => [...new Set(names)].sort((a, b) => a.localeCompare(b));
const apps = computed(() => sorted(props.rules.map((r) => r.app)).map((name) => ({ id: name, name })));
const nameOf = (option: { name: string }) => option.name;
/** Only the projects some rule points at, so neither menu offers an empty list. */
const ruleProjects = computed(() =>
    [...new Set(props.rules.map((r) => r.project_id))]
        .map((id) => ({ id, name: projectName(id) }))
        .filter((p) => p.name)
        .sort((a, b) => a.name.localeCompare(b.name)),
);
const rows = computed(() =>
    orderRules(filterRules(narrowRules(props.rules, { app: onlyApp.value, project: onlyProject.value }), query.value, projectName), sort.value, projectName),
);
/** What Assign and Remove act on, and what the count says: the ticked rows on show. A tick a filter has hidden is kept, but nothing is done to a row nobody can see. */
const picked = computed(() => rows.value.filter((r) => selected.value.has(idOf(r))));
const allShown = computed(() => rows.value.length > 0 && rows.value.every((r) => selected.value.has(idOf(r))));

// a rule that has gone (removed here, or by the Insights window) is not still selected
watch(
    () => props.rules,
    (rules) => {
        const ids = new Set(rules.map(idOf));
        selected.value = new Set([...selected.value].filter((id) => ids.has(id)));
        // nor is a filter still set on an app or project whose last rule went
        if (!rules.some((r) => r.app === onlyApp.value)) onlyApp.value = '';
        if (!rules.some((r) => r.project_id === onlyProject.value)) onlyProject.value = '';
    },
);

const toggle = (rule: FocusRule) => {
    const next = new Set(selected.value);
    const id = idOf(rule);
    if (!next.delete(id)) next.add(id);
    selected.value = next;
};
/** The header's box: every row on show, or none of them. Rows a search has hidden keep what they had. */
const toggleAll = () => {
    const next = new Set(selected.value);
    const on = !allShown.value;
    for (const rule of rows.value) {
        if (on) next.add(idOf(rule));
        else next.delete(idOf(rule));
    }
    selected.value = next;
};
const sortBy = (by: RuleSort['by']) => {
    sort.value = { by, desc: sort.value.by === by ? !sort.value.desc : false };
};
const assign = (projectId: string) => {
    if (projectId && picked.value.length) emit('assign', picked.value, projectId);
};
</script>

<template>
    <div class="rules-editor">
        <div class="tools">
            <input v-model="query" type="search" class="search" :placeholder="t('focus.searchRules')" :aria-label="t('focus.searchRules')" autocomplete="off" spellcheck="false" />
            <!-- both searchable: the apps are few, the projects need not be -->
            <SearchSelect
                v-model="onlyApp"
                class="pick filter"
                :options="apps"
                :text="nameOf"
                :label="nameOf"
                :placeholder="t('focus.allApps')"
                :none-label="t('focus.allApps')"
                :search-placeholder="t('focus.searchApps')"
                :empty="t('focus.noApps')"
            />
            <SearchSelect
                v-model="onlyProject"
                class="pick filter"
                :options="ruleProjects"
                :text="nameOf"
                :label="nameOf"
                :placeholder="t('focus.allProjects')"
                :none-label="t('focus.allProjects')"
                :search-placeholder="t('form.searchProject')"
                :empty="t('form.noProjects')"
            />
            <span class="rule" aria-hidden="true"></span>
            <!-- what is done to the ticked rows: point them at another project, or drop them -->
            <ProjectPicker
                class="pick assign"
                :class="{ idle: !picked.length }"
                model-value=""
                :projects="projects"
                :placeholder="t('focus.assign')"
                :search-placeholder="t('form.searchProject')"
                :empty="t('form.noProjects')"
                :no-client="t('form.noClient')"
                create-label=""
                @update:model-value="assign"
            />
            <button class="push" :disabled="!picked.length" @click="emit('remove', picked)">{{ t('focus.removeRule') }}</button>
        </div>

        <div class="table" role="table" :aria-label="t('focus.rules')">
            <div class="row head" role="row">
                <span class="cell tick" role="columnheader"><input type="checkbox" :checked="allShown" :indeterminate.prop="!allShown && picked.length > 0" :disabled="!rows.length" :aria-label="t('focus.rules')" @change="toggleAll" /></span>
                <button class="cell sorter" role="columnheader" :aria-sort="sort.by === 'place' ? (sort.desc ? 'descending' : 'ascending') : 'none'" @click="sortBy('place')">
                    {{ t('focus.rulePlace') }}<span v-if="sort.by === 'place'" class="arrow" aria-hidden="true">{{ sort.desc ? '▾' : '▴' }}</span>
                </button>
                <button class="cell sorter" role="columnheader" :aria-sort="sort.by === 'project' ? (sort.desc ? 'descending' : 'ascending') : 'none'" @click="sortBy('project')">
                    {{ t('focus.ruleProject') }}<span v-if="sort.by === 'project'" class="arrow" aria-hidden="true">{{ sort.desc ? '▾' : '▴' }}</span>
                </button>
            </div>
            <div class="body">
                <label v-for="rule in rows" :key="idOf(rule)" class="row" :class="{ on: selected.has(idOf(rule)) }" role="row">
                    <span class="cell tick" role="cell"><input type="checkbox" :checked="selected.has(idOf(rule))" @change="toggle(rule)" /></span>
                    <span class="cell place" role="cell" :title="rule.key ? `${rule.key} (${rule.app})` : rule.app">
                        {{ rulePlace(rule) }}<span v-if="rule.key" class="app">{{ rule.app }}</span>
                    </span>
                    <!-- a project the workspace no longer has: the rule matches nothing until it is pointed elsewhere -->
                    <span class="cell project" role="cell" :class="{ gone: !projectName(rule.project_id) }">{{ projectName(rule.project_id) || '—' }}</span>
                </label>
            </div>
        </div>

        <div class="foot">
            <span class="muted">{{ t('focus.selected', { count: picked.length }) }}</span>
            <button class="push" @click="emit('close')">{{ t('presets.done') }}</button>
        </div>
    </div>
</template>

<style scoped>
.rules-editor {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 20px 28px 22px;
    font-size: 13px;
}
.tools {
    display: flex;
    align-items: center;
    gap: 8px;
}
.search {
    flex: 1 1 0;
    min-width: 0;
    padding: 2px 8px;
    border-radius: 6px;
    font-size: 13px;
    line-height: 18px;
}
.filter {
    flex: 0 0 128px;
    width: 128px;
}
/* "All apps" is a choice in force, not a field left empty */
.filter :deep(.picker-button.placeholder) {
    color: inherit;
}
.filter :deep(.picker-list) {
    width: 220px;
}
/* the filters to its left say which rows show; what is right of it acts on the ticked ones */
.rule {
    align-self: stretch;
    width: 1px;
    margin: 2px 2px;
    background: var(--border);
}
.assign {
    flex: 0 0 130px;
    width: 130px;
}
.assign.idle {
    opacity: 0.5;
    pointer-events: none;
}
.pick :deep(.picker-button),
.pick :deep(input) {
    padding: 2px 8px;
    border-radius: 6px;
    font-size: 13px;
    line-height: 18px;
}
/* the list hangs from the button's right edge: it is wider than the button and the window ends there */
.assign :deep(.picker-list) {
    left: auto;
    right: 0;
    width: 260px;
}

.table {
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg-raised);
    /* the height of ten rows and the header, however many there are: the window does not change size while the list is searched */
    height: 287px;
    overflow-y: auto;
    overscroll-behavior: contain;
}
.row {
    display: grid;
    grid-template-columns: 30px minmax(0, 1fr) minmax(0, 0.8fr);
    align-items: center;
    min-height: 26px;
}
.head {
    /* inside the scroller, so its columns stand over the rows' whatever the scrollbar takes */
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--bg-raised);
    border-bottom: 1px solid var(--border);
    color: var(--muted);
    font-size: 11px;
}
.body .row:nth-child(even) {
    background: color-mix(in srgb, var(--text) 4%, transparent);
}
.body .row.on {
    background: color-mix(in srgb, var(--pane-accent, var(--accent)) 16%, transparent);
}
.cell {
    min-width: 0;
    padding: 0 8px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}
.tick {
    display: flex;
    justify-content: center;
    padding: 0 0 0 4px;
}
.sorter {
    text-align: left;
    line-height: 24px;
    border-left: 1px solid var(--border);
}
.arrow {
    margin-left: 4px;
}
.app,
.muted,
.gone {
    color: var(--muted);
}
.app {
    margin-left: 6px;
}

.foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
}
.push {
    padding: 2px 11px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg-raised);
    box-shadow: 0 0.5px 1px rgba(0, 0, 0, 0.12);
    font-size: 13px;
    line-height: 18px;
    white-space: nowrap;
}
.push:hover:not(:disabled) {
    background: color-mix(in srgb, var(--text) 5%, var(--bg-raised));
}
.push:disabled {
    color: var(--muted);
    cursor: default;
}
</style>
