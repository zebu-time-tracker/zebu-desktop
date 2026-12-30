import { toDateString } from './api';
import { i18n, intlLocale } from './i18n';
import { endedDate, type ProjectDates } from './projectDates';

/** "Ended Dec 23" for a project that ended before `date`, the day the time is for (today when not given), else ''. */
export const endedLabel = (project: ProjectDates | null | undefined, date?: string): string => {
    const today = toDateString(new Date());
    const end = endedDate(project, date || today, today, intlLocale.value);
    return end && i18n.global.t('form.ended', { date: end });
};
