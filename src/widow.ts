// No word alone on the last line of a name that wraps: "Engineering Project -"
// over "2026" becomes "Engineering" over "Project - 2026". The last two words
// are tied with a no-break space, which every webview respects; `text-wrap:
// pretty` (style.css) does sentences, where the webview knows it.

/** Longer than this tied together, and the line above would be left too short. */
const LONGEST = 24;

/**
 * A line may still break between a dash and a no-break space (Unicode's own
 * rule); a word joiner in between forbids it. It takes no room.
 */
const join = (text: string) => text.replace(/([^\p{L}\p{N}\s])\u00a0/gu, '$1\u2060\u00a0');

const tie = (text: string): string => {
    const words = text.split(' ');
    let from = words.length - 2;
    while (from > 0 && !/[\p{L}\p{N}]/u.test(words[from])) from--; // "-" is not company: take the word before it too
    if (from < 1) return text;
    const end = words.slice(from);
    if ([...end.join(' ')].length > LONGEST) return text;
    return [...words.slice(0, from), end.join('\u00a0')].join(' ');
};

/** For showing only: the characters are not those of the name. */
export const noWidow = (text: string): string => join(tie(text));

/** "Task - notes" wraps as one text, and is clicked as two. */
export const noWidowWork = (task: string | null, notes: string | null) => {
    const text = tie([task, notes].filter(Boolean).join(' - '));
    const cut = task?.length ?? 0;
    return { task: join(text.slice(0, cut)), dash: task && notes ? join(text.slice(cut, cut + 3)) : '', notes: notes ? join(text.slice(-notes.length)) : '' };
};
