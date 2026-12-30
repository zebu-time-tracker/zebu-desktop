// When a project has ended, and whether it still takes time (issue 556). A
// workspace that predates the dates sends neither field: such a project never
// ended and takes time on any day. All days are YYYY-MM-DD.

export interface ProjectDates {
    /** The project's last day. */
    ends_on?: string | null;
    /** The last day time can be dated on it; null for any day. */
    tracking_ends_on?: string | null;
}

/** Whether time dated `date` can go on this project. A project we do not know is the server's to refuse. */
export const takesTimeOn = (project: ProjectDates | null | undefined, date: string): boolean => !project?.tracking_ends_on || date <= project.tracking_ends_on;

/** The end date as the label writes it ("Dec 23", with the year when it is not `today`'s) for a project that ended before `date`, else ''. */
export const endedDate = (project: ProjectDates | null | undefined, date: string, today: string, locale: string): string => {
    const end = project?.ends_on;
    if (!end || end >= date) return '';
    const year = end.slice(0, 4) === today.slice(0, 4) ? {} : ({ year: 'numeric' } as const);
    return new Date(`${end}T00:00:00`).toLocaleDateString(locale, { month: 'short', day: 'numeric', ...year });
};
