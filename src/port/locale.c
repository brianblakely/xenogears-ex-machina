/*
 * The game's text in the player's language (docs/runtime.md, Languages).
 * The host installs every language's translations at XEM_LOCALE, outside
 * the PS1's addresses and outside snapshots, as it places the Kanji font,
 * and says which language is active (xem_core::locale). A message window
 * takes its text only through window_queue_message, window_render_text_line
 * and the insertions (window_insert_text; docs/scripts/text-control.md):
 * there each text the game passes is named by the FNV-1a 64 hash of its
 * bytes through its closing 00, walked as window_reveal_text walks them,
 * and the translation with that hash, if the active language has one, is
 * passed instead. The game's own bytes and pointers stay as they are; a
 * window's text pointer then points at the translation, which stays
 * installed whichever language is active later, so a window keeps
 * revealing the text it began.
 *
 * A language may read one original text differently from place to place
 * (a jukebox whose lists all say "track00" gets each tune's title). Such a
 * translation is of one table entry alone, named by the text's hash carried
 * on over the entry's index, its offset in its table and the count its
 * table's header gives, its last entry's number (tools/translations.py
 * place_key). The game takes an entry from a table through
 * text_get_resource_entry, which knows all three: when the active language
 * translates that entry alone, the entry it returns is the translation,
 * which the window functions then pass on as it is (it lies outside RAM, so
 * they name it nothing). The party's and the Gears' names, text the game
 * data holds 20 bytes a slot, are entries alike: slot n is entry n at 20 n
 * of a table of 31.
 *
 * A field message's window takes its columns and rows from the message's
 * table (text_get_message_columns, text_get_message_rows): a translation
 * that needs more gets them. The letters a language adds to the font are
 * two-byte glyphs from 0xFF20 (0xFF xx is a two-byte glyph the original
 * text never uses but for 0xFFFF): text_get_glyph_width gives them the
 * narrow letters' 2 columns, or the wide glyphs' 3 where the host's recipe
 * says so, and text_draw_glyph draws each through the original's own
 * drawing of glyph 0xFFFF, whose rows (text_special_glyph_rows) hold the
 * letter while it draws: a letter of the game's font with rows taken out,
 * turned a half turn or blanked and an accent drawn over it, the host's
 * recipe. The rows are put back before it returns, and nothing waits in
 * between.
 *
 * The menus' command labels (Status, Equip, Buy ...) are not text: they are
 * sheet entries 0x123-0x149 of the menu's sprite sheet, words drawn in its
 * textures. When a menu has loaded its resources (the five loaders below,
 * each the original's first), each such entry the active language
 * translates (named by the hash of the entry's bytes, its parts' places in
 * the textures) is drawn with the game's text renderer in the game's font
 * into texture page (448, 256), which no menu uses, and the entry made one
 * part showing it with the text palette the menus load at (0, 0x1D1). The
 * line image is a heap block, as the menus' own are: the transfer to VRAM
 * reads RAM. The stat panels' words (Attack, Defense, Weight ...) are sheet
 * entries 0xDE-0xF8 composed of the sheet's small font, a part a letter: a
 * translated one is spelled anew with the same font's letter cells, as many
 * parts as letters, ending where the original ended (the panels align them
 * right); a word ending in % keeps the original's % (its rightmost part).
 * A few words are rows of single letters in an overlay's tables, a sheet
 * image (a small font cell) and an x a slot: the field menu's and the
 * status panels' "Next LV" (menu_load_resources) and the gear shop's FUEL
 * and WEIGHT (gear_shop_load_resources). A translated row is named by the
 * hash of its slots' images and spelled anew from its first x, 8 pixels a
 * letter as the original rows set theirs, the slots it leaves showing its
 * last letter again in place, as the original rows repeat theirs.
 *
 * A script the game's font has no letters for (Chinese) brings a font of its
 * own, installed with the translations: its character n is the two-byte glyph
 * 0xE0 + n / 238, 0x10 + n % 238, 3 columns wide, drawn through 0xFFFF like
 * the rest (no second byte is a first byte of the game's own two-byte glyphs,
 * so a window whose language changes under it still ends where its text does).
 * The host lowers the font's two-byte threshold to 0xE0 while that
 * language is active, as it does to 0xF0 for Japanese. The stat panels' words
 * stand 8 pixels apart, too close for the font's 11 rows and beyond the small
 * font's letters: such a language's are written in characters 7 rows tall and
 * drawn into the labels' page, and the Gear shop's FUEL and WEIGHT show the
 * stat words' pictures in place of their letters.
 *
 * With no language active (the original's English) every function is the
 * original's. The port keeps no data of its own.
 */
#include "common.h"
#include "psyq/libgpu.h"
#include "resident/heap.h"
#include "resident/sprite.h"
#include "resident/text.h"
#include "resident/window.h"
#include "xem/memory.h"

/* The host's translations (xem_core::locale::BASE), its layout below. */
#define XEM_LOCALE 0x20000000
#define XEM_LOCALE_MAGIC 0x32434C58 /* "XLC2" */
/* A language's first added glyph's second byte (0xFF20). */
#define XEM_LOCALE_FIRST_GLYPH 0x20
/* The longest text the port names: the original's are under 2 KiB. */
#define XEM_TEXT_LIMIT 4096
#define XEM_RAM 0x80000000
#define XEM_RAM_END 0x80200000

typedef struct {
    u32 magic;
    u32 active;      /* 0: the original's text; n: language n */
    u32 languages;
    u32 glyphs;      /* address of `glyph_count` XemLocaleGlyph */
    u32 glyph_count;
    u32 japanese;    /* address of the XemLocaleJapanese, or 0: language `languages` + 1 */
    u32 font;        /* address of a shipped language's own font, 11 halfwords a character, or 0 */
    u32 font_count;  /* its characters */
} XemLocaleHeader;

/* Language n (1-based) follows the header at n - 1. */
typedef struct {
    u32 texts;       /* address of `count` XemLocaleText, ascending by hash: a text wherever a window takes it */
    u32 count;
    u32 entries;     /* address of `entry_count` XemLocaleText, ascending by name: a text in one table entry alone */
    u32 entry_count;
} XemLocaleLanguage;

/* The Japanese release's text (xem_core::locale::install_japanese), after
 * the shipped languages: its font block and its translations. */
typedef struct {
    u32 font;        /* text_install_font's format */
    u32 font_bytes;
    XemLocaleLanguage language;
} XemLocaleJapanese;

typedef struct {
    u32 hash_low;
    u32 hash_high;
    u32 text;        /* the translation's bytes, through its 00 */
    u8 columns;      /* its widest line, in the window's 4-pixel columns */
    u8 rows;         /* its longest page's lines */
    u16 reserved;
} XemLocaleText;

typedef struct {
    u8 base;         /* the one-byte glyph it is drawn from */
    u8 flags;        /* XEM_LOCALE_GLYPH_WIDE, XEM_LOCALE_GLYPH_TURN */
    u16 drop;        /* rows taken out of the base (bit n row n), those above moving down */
    u16 clear;       /* rows blanked */
    u16 accent[11];  /* rows drawn over it */
} XemLocaleGlyph;

/* It advances the wide glyphs' 3 columns, not a letter's 2. */
#define XEM_LOCALE_GLYPH_WIDE 1
/* The base is turned a half turn within its own ink (¡ and ¿ from ! and ?). */
#define XEM_LOCALE_GLYPH_TURN 2

s16 xem_original_window_queue_message(Window *window, s32 message);
s32 xem_original_window_render_text_line(u8 *text, void *image, s16 width, s32 flags);
void xem_original_window_insert_text(Window *window, u8 *text);
u8 *xem_original_text_get_resource_entry(u8 *resource, s32 index);
u8 xem_original_text_get_message_columns(u16 *table, s32 index);
u8 xem_original_text_get_message_rows(u16 *table, s32 index);
s32 xem_original_text_get_glyph_width(u16 first, u16 second);
void xem_original_text_draw_glyph(s32 first, u16 second, u16 *image, s16 stride, s32 plane);
u16 *text_get_font(void);
/* resident/menu.h's MenuState *menu_state_current, read as its address
 * (the header's layout checks hold for the game's 32-bit pointers only):
 * the menu's sprite sheet is at +0x2DC. */
extern u32 menu_state_current;
#define XEM_MENU_SHEET 0x2DC
void xem_original_menu_load_resources(void);
void xem_original_item_shop_load_resources(void);
void xem_original_gear_shop_load_resources(void);
void xem_original_member_change_load_resources(void);
void xem_original_name_entry_load_resources(void);

static const XemLocaleHeader *xem_locale_header(void) {
    const XemLocaleHeader *header = (const XemLocaleHeader *)(XemUintptr)XEM_LOCALE;

    return header->magic == XEM_LOCALE_MAGIC ? header : NULL;
}

/* The active language's translations, or NULL for the original's text. */
static const XemLocaleLanguage *xem_locale_language(void) {
    const XemLocaleHeader *header = xem_locale_header();

    if (header == NULL || header->active == 0) {
        return NULL;
    }
    if (header->active == header->languages + 1 && header->japanese != 0) {
        return &((const XemLocaleJapanese *)(XemUintptr)header->japanese)->language;
    }
    if (header->active > header->languages) {
        return NULL;
    }
    return (const XemLocaleLanguage *)(header + 1) + (header->active - 1);
}

/* The bytes of a text in RAM through its closing 00, as window_reveal_text
 * walks it (tools/translations.py text_bytes): a two-byte glyph from 0xFE
 * on, a control 0F with its sub-code's operands. 0 for a text the port does
 * not name: outside RAM, or without its 00 within XEM_TEXT_LIMIT bytes and
 * the RAM's end. */
u32 xem_text_length(const u8 *text) {
    u32 address = (u32)(XemUintptr)text;
    u32 limit;
    u32 at;
    u8 byte;

    if (address < XEM_RAM || address >= XEM_RAM_END) {
        return 0;
    }
    limit = XEM_RAM_END - address;
    if (limit > XEM_TEXT_LIMIT) {
        limit = XEM_TEXT_LIMIT;
    }
    for (at = 0; at < limit;) {
        byte = text[at];
        if (byte == 0) {
            return at + 1;
        }
        if (byte == 0x0F) {
            if (at + 1 >= limit) {
                return 0;
            }
            byte = text[at + 1];
            at += byte == 0x04 || byte == 0x0B ? 2 : byte == 0x03 ? 4 : 3;
        } else if (byte >= 0xFE) {
            at += 2;
        } else {
            at += 1;
        }
    }
    return 0;
}

#define XEM_FNV_BASIS 0xCBF29CE484222325ULL

/* FNV-1a 64 carried on over `length` bytes. */
static unsigned long long xem_fnv(unsigned long long hash, const u8 *bytes, u32 length) {
    u32 i;

    for (i = 0; i < length; i++) {
        hash = (hash ^ bytes[i]) * 0x100000001B3ULL;
    }
    return hash;
}

/* The record named `hash` among `count` ascending by name, or NULL. */
static const XemLocaleText *xem_locale_search(u32 records, u32 count, unsigned long long hash) {
    const XemLocaleText *texts = (const XemLocaleText *)(XemUintptr)records;
    const XemLocaleText *entry;
    unsigned long long found;
    u32 low = 0;
    u32 high = count;
    u32 middle;

    while (low < high) {
        middle = low + (high - low) / 2;
        entry = &texts[middle];
        found = (unsigned long long)entry->hash_high << 32 | entry->hash_low;
        if (found == hash) {
            return entry;
        }
        if (found < hash) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    return NULL;
}

/* The active language's translation of the `length` bytes at `bytes`, by
 * their FNV-1a 64 hash, or NULL. */
static const XemLocaleText *xem_locale_lookup(const u8 *bytes, u32 length) {
    const XemLocaleLanguage *language = xem_locale_language();

    if (language == NULL || length == 0) {
        return NULL;
    }
    return xem_locale_search(language->texts, language->count, xem_fnv(XEM_FNV_BASIS, bytes, length));
}

/* The active language's translation of `text`, or NULL. */
static const XemLocaleText *xem_locale_find(const u8 *text) {
    return xem_locale_language() != NULL ? xem_locale_lookup(text, xem_text_length(text)) : NULL;
}

/* The active language's translation of `text` in one table entry alone:
 * entry `index` at `offset` of a table whose header counts `count` (its last
 * entry's number), named by the text's hash
 * carried on over the three as halfwords (tools/translations.py place_key).
 * NULL where the language translates no entry alone or not this one. */
static const XemLocaleText *xem_locale_place(const u8 *text, u32 index, u32 offset, u32 count) {
    const XemLocaleLanguage *language = xem_locale_language();
    u8 place[6];
    u32 length;

    if (language == NULL || language->entry_count == 0) {
        return NULL;
    }
    length = xem_text_length(text);
    if (length == 0) {
        return NULL;
    }
    place[0] = (u8)index;
    place[1] = (u8)(index >> 8);
    place[2] = (u8)offset;
    place[3] = (u8)(offset >> 8);
    place[4] = (u8)count;
    place[5] = (u8)(count >> 8);
    return xem_locale_search(language->entries, language->entry_count, xem_fnv(xem_fnv(XEM_FNV_BASIS, text, length), place, 6));
}

/* Entry `index` of the text table `resource` (a count, 0, then the entries'
 * offsets), as the active language translates that entry alone. */
static const XemLocaleText *xem_locale_entry(const u8 *resource, s32 index) {
    const u16 *table = (const u16 *)resource;

    return xem_locale_place(resource + table[index + 2], (u32)index, table[index + 2], table[0]);
}

/* The party's and the Gears' names as entries: slot n is entry n at 20 n of
 * a table of 31. They are the first bytes of resident/gamedata.h's GameData
 * game_data (names[31][0x14]), read here as its bytes: the header's layout
 * checks hold for the game's 32-bit pointers only. */
extern u8 game_data[];
#define XEM_NAME_SLOTS 31
#define XEM_NAME_BYTES 20

static const XemLocaleText *xem_locale_name(const u8 *text) {
    u32 offset = (u32)(XemUintptr)text - XEM_ADDRESS_OF(game_data);

    if (offset >= XEM_NAME_SLOTS * XEM_NAME_BYTES || offset % XEM_NAME_BYTES != 0) {
        return NULL;
    }
    return xem_locale_place(text, offset / XEM_NAME_BYTES, offset, XEM_NAME_SLOTS);
}

static u8 *xem_translate(u8 *text) {
    const XemLocaleText *found = xem_locale_name(text);

    if (found == NULL) {
        found = xem_locale_find(text);
    }
    return found != NULL ? (u8 *)(XemUintptr)found->text : text;
}

u8 *text_get_resource_entry(u8 *resource, s32 index) {
    const XemLocaleText *found = xem_locale_language() != NULL ? xem_locale_entry(resource, index) : NULL;

    return found != NULL ? (u8 *)(XemUintptr)found->text : xem_original_text_get_resource_entry(resource, index);
}

/* The translation of a table's entry: of that entry alone, else of its text. */
static const XemLocaleText *xem_locale_message(u16 *table, s32 index) {
    const XemLocaleText *found;

    if (xem_locale_language() == NULL) {
        return NULL;
    }
    found = xem_locale_entry((const u8 *)table, index);
    return found != NULL ? found : xem_locale_find(xem_original_text_get_resource_entry((u8 *)table, index));
}

s16 window_queue_message(Window *window, s32 message) {
    return xem_original_window_queue_message(window, (s32)(u32)(XemUintptr)xem_translate((u8 *)(XemUintptr)(u32)message));
}

s32 window_render_text_line(u8 *text, void *image, s16 width, s32 flags) {
    return xem_original_window_render_text_line(xem_translate(text), image, width, flags);
}

void window_insert_text(Window *window, u8 *text) {
    xem_original_window_insert_text(window, xem_translate(text));
}

u8 text_get_message_columns(u16 *table, s32 index) {
    u8 columns = xem_original_text_get_message_columns(table, index);
    const XemLocaleText *found = xem_locale_message(table, index);

    return found != NULL && found->columns > columns ? found->columns : columns;
}

u8 text_get_message_rows(u16 *table, s32 index) {
    u8 rows = xem_original_text_get_message_rows(table, index);
    const XemLocaleText *found = xem_locale_message(table, index);

    return found != NULL && found->rows > rows ? found->rows : rows;
}

/* The recipe of glyph (first, second) when it is a language's added glyph:
 * every installed language's, whichever is active, so a window goes on
 * revealing a translation begun before the player changed language. */
static const XemLocaleGlyph *xem_locale_glyph(u16 first, u16 second) {
    const XemLocaleHeader *header;

    if (first != 0xFF || second < XEM_LOCALE_FIRST_GLYPH || second == 0xFF) {
        return NULL;
    }
    header = xem_locale_header();
    if (header == NULL || second - XEM_LOCALE_FIRST_GLYPH >= header->glyph_count) {
        return NULL;
    }
    return (const XemLocaleGlyph *)(XemUintptr)header->glyphs + (second - XEM_LOCALE_FIRST_GLYPH);
}

/* The Japanese text's glyphs (xem_core::japanese): the host lowers the
 * font's two-byte threshold to 0xF0 while it is active, and its texts
 * carry the Japanese font's one-byte glyph c as F0 c and its two-byte glyph
 * L s as (F1 + L - F8) s; F8 c is the game's own one-byte glyph c (a
 * developers' placeholder 0xF0-0xFD left untranslated). */
#define XEM_JAPANESE_ONE_BYTE 0xF0
#define XEM_JAPANESE_LAST_PAGE 0xF7
#define XEM_OWN_GLYPH 0xF8
#define XEM_FONT_GLYPH_BYTES 22
#define XEM_FONT_PAGE_BYTES 0x1600

/* Whether the active language is the Japanese text. */
static s32 xem_japanese_active(void) {
    const XemLocaleHeader *header = xem_locale_header();

    return header != NULL && header->japanese != 0 && header->active == header->languages + 1;
}

/* A shipped language's own font (xem_core::locale): pages 0xE0-0xEF of 238
 * characters, each second byte 0x10-0xFD. */
#define XEM_FONT_FIRST_PAGE 0xE0
#define XEM_FONT_LAST_PAGE 0xEF
#define XEM_FONT_FIRST_SECOND 0x10
#define XEM_FONT_PAGE_GLYPHS 238

/* The rows of that font's glyph (first, second), or NULL when it is none of
 * its: every installed language's, whichever is active. */
static const u16 *xem_font_glyph(u16 first, u16 second) {
    const XemLocaleHeader *header;
    u32 index;

    if (first < XEM_FONT_FIRST_PAGE || first > XEM_FONT_LAST_PAGE || second < XEM_FONT_FIRST_SECOND ||
        second >= XEM_FONT_FIRST_SECOND + XEM_FONT_PAGE_GLYPHS) {
        return NULL;
    }
    header = xem_locale_header();
    index = (first - XEM_FONT_FIRST_PAGE) * XEM_FONT_PAGE_GLYPHS + (second - XEM_FONT_FIRST_SECOND);
    if (header == NULL || header->font == 0 || index >= header->font_count) {
        return NULL;
    }
    return (const u16 *)(XemUintptr)header->font + 11 * index;
}

/* The rows of glyph (first, second) of a font block (text_install_font:
 * halfword 1 the glyphs' offset, 2 the threshold, 3 the two-byte pages'
 * offset, 6 the first one-byte code) of `bytes` bytes: a one-byte glyph
 * when `first` is 0, else on page `first` - threshold; NULL outside it. */
static const u16 *xem_font_rows(const u16 *font, u32 bytes, u16 first, u16 second) {
    u32 at;

    if (first == 0) {
        if (second < font[6]) {
            return NULL;
        }
        at = font[1] + (second - font[6]) * XEM_FONT_GLYPH_BYTES;
    } else {
        if (first < font[2]) {
            return NULL;
        }
        at = font[1] + font[3] + second * XEM_FONT_GLYPH_BYTES + (first - font[2]) * XEM_FONT_PAGE_BYTES;
    }
    return at + XEM_FONT_GLYPH_BYTES <= bytes ? (const u16 *)((const u8 *)font + at) : NULL;
}

/* The rows the port draws (first, second) from, and its columns, when it is
 * one of the Japanese text's glyphs or (the threshold lowered) a two-byte
 * glyph of the game's font; NULL when the original draws it. */
static const u16 *xem_japanese_glyph(u16 first, u16 second, s32 *columns) {
    const XemLocaleHeader *header = xem_locale_header();
    const u16 *font = text_get_font();
    const XemLocaleJapanese *record;
    const u16 *japanese;
    u16 lead;

    if (header == NULL || header->japanese == 0) {
        return NULL;
    }
    record = (const XemLocaleJapanese *)(XemUintptr)header->japanese;
    japanese = (const u16 *)(XemUintptr)record->font;
    if (first == XEM_JAPANESE_ONE_BYTE) {
        *columns = (u32)(second - japanese[6]) < japanese[4] ? 2 : 3;
        return xem_font_rows(japanese, record->font_bytes, 0, second);
    }
    if (first > XEM_JAPANESE_ONE_BYTE && first <= XEM_JAPANESE_LAST_PAGE) {
        lead = japanese[2] + (first - XEM_JAPANESE_ONE_BYTE - 1);
        *columns = lead == japanese[2] && second < japanese[5] ? 2 : 3;
        return xem_font_rows(japanese, record->font_bytes, lead, second);
    }
    if (font == NULL) {
        return NULL;
    }
    if (first == XEM_OWN_GLYPH) {
        *columns = xem_original_text_get_glyph_width(0, second);
        return xem_font_rows(font, 0xFFFFFFFF, 0, second);
    }
    if (first >= font[2] && first != 0xFF && xem_japanese_active()) {
        *columns = xem_original_text_get_glyph_width(first, second);
        return xem_font_rows(font, 0xFFFFFFFF, first, second);
    }
    return NULL;
}

/* A glyph row's column (0-11): the first eight are the low byte's bits 7-0,
 * the next four the high byte's bits 7-4. */
static u16 xem_glyph_column(s32 column) {
    return column < 8 ? (u16)(0x80 >> column) : (u16)(0x8000 >> (column - 8));
}

/* Turn `rows` a half turn within the box their ink fills, which stays where
 * it was. */
static void xem_turn_rows(u16 *rows) {
    u16 turned[11];
    u16 ink = 0;
    s32 top = -1;
    s32 bottom = -1;
    s32 left = -1;
    s32 right = -1;
    s32 row;
    s32 column;

    for (row = 0; row < 11; row++) {
        if (rows[row] != 0) {
            top = top < 0 ? row : top;
            bottom = row;
        }
        ink |= rows[row];
        turned[row] = 0;
    }
    for (column = 0; column < 12; column++) {
        if (ink & xem_glyph_column(column)) {
            left = left < 0 ? column : left;
            right = column;
        }
    }
    if (top < 0) {
        return;
    }
    for (row = top; row <= bottom; row++) {
        for (column = left; column <= right; column++) {
            if (rows[row] & xem_glyph_column(column)) {
                turned[top + bottom - row] |= xem_glyph_column(left + right - column);
            }
        }
    }
    for (row = 0; row < 11; row++) {
        rows[row] = turned[row];
    }
}

/* Draw `rows` through the original's drawing of the special glyph 0xFFFF,
 * whose rows hold them while it draws. */
static void xem_draw_rows(const u16 *rows, u16 *image, s16 stride, s32 plane) {
    u16 saved[11];
    s32 row;

    for (row = 0; row < 11; row++) {
        saved[row] = text_special_glyph_rows[row];
        text_special_glyph_rows[row] = rows[row];
    }
    xem_original_text_draw_glyph(0xFF, 0xFF, image, stride, plane);
    for (row = 0; row < 11; row++) {
        text_special_glyph_rows[row] = saved[row];
    }
}

s32 text_get_glyph_width(u16 first, u16 second) {
    const XemLocaleGlyph *glyph = xem_locale_glyph(first, second);
    s32 columns;

    if (glyph != NULL) {
        return (glyph->flags & XEM_LOCALE_GLYPH_WIDE) ? 3 : 2;
    }
    if (xem_font_glyph(first, second) != NULL) {
        return 3;
    }
    if (xem_japanese_glyph(first, second, &columns) != NULL) {
        return columns;
    }
    return xem_original_text_get_glyph_width(first, second);
}

void text_draw_glyph(s32 first, u16 second, u16 *image, s16 stride, s32 plane) {
    const XemLocaleGlyph *glyph = xem_locale_glyph((u16)first, second);
    u16 *font = text_get_font();
    const u16 *base;
    u16 saved[11];
    s32 from;
    s32 to;
    s32 row;
    const u16 *rows = glyph == NULL ? xem_font_glyph((u16)first, second) : NULL;

    if (glyph == NULL && rows == NULL) {
        rows = xem_japanese_glyph((u16)first, second, &from);
    }
    if (rows != NULL) {
        xem_draw_rows(rows, image, stride, plane);
        return;
    }
    if (glyph == NULL || font == NULL) {
        xem_original_text_draw_glyph(first, second, image, stride, plane);
        return;
    }
    /* text_install_font: halfword 1 the glyphs' offset, 6 the first
     * one-byte glyph's code; 22 bytes a glyph. */
    base = (const u16 *)((u8 *)font + font[1] + (glyph->base - font[6]) * 22);
    for (row = 0; row < 11; row++) {
        saved[row] = text_special_glyph_rows[row];
    }
    to = 10;
    for (from = 10; from >= 0; from--) {
        if (!((glyph->drop >> from) & 1)) {
            text_special_glyph_rows[to--] = base[from];
        }
    }
    while (to >= 0) {
        text_special_glyph_rows[to--] = 0;
    }
    if (glyph->flags & XEM_LOCALE_GLYPH_TURN) {
        xem_turn_rows(text_special_glyph_rows);
    }
    for (row = 0; row < 11; row++) {
        if ((glyph->clear >> row) & 1) {
            text_special_glyph_rows[row] = 0;
        }
        text_special_glyph_rows[row] |= glyph->accent[row];
    }
    xem_original_text_draw_glyph(0xFF, 0xFF, image, stride, plane);
    for (row = 0; row < 11; row++) {
        text_special_glyph_rows[row] = saved[row];
    }
}

/* The menus' command labels: their sheet entries, where they are drawn, the
 * widest a label may be (in the renderer's 4-pixel columns, a line image of
 * that many columns plus 3 halfwords a row) and the rows a line takes. */
#define XEM_LABEL_FIRST 0x123
#define XEM_LABEL_LAST 0x149
#define XEM_LABEL_PAGE_X 448
#define XEM_LABEL_PAGE_Y 256
#define XEM_LABEL_PAGE_WIDTH 64 /* halfwords: 256 4-bit texels */
#define XEM_LABEL_COLUMNS 59
#define XEM_LABEL_STRIDE (XEM_LABEL_COLUMNS + 3)
#define XEM_LABEL_ROWS 13
#define XEM_LABEL_CLUT_X 0
#define XEM_LABEL_CLUT_Y 0x1D1

/* The stat panels' words, a part a letter of the sheet's small font. */
#define XEM_WORD_FIRST 0xDE
#define XEM_WORD_LAST 0xF8
#define XEM_WORD_WEIGHT 0xE6
#define XEM_WORD_FUEL 0xF5
#define XEM_WORD_PARTS 12
#define XEM_SMALL_ADVANCE 6

/* Whether a text begins with a character of a shipped language's own font. */
static s32 xem_text_in_font(const u8 *text) {
    return text[0] != 0 && xem_font_glyph(text[0], text[1]) != NULL;
}

/* Draw each command label the active language translates into texture page
 * (448, 256), left to right and down in 13-row lines, and make its entry
 * one part showing it, where the original's first part was (two rows up, as
 * the font's 13 rows centre on the original's 9). A stat panels' word in the
 * language's own font is drawn alike: its characters are 7 rows tall from
 * the glyph's first, which the line image holds one row down, and it ends
 * where the original's last letter ended. */
void xem_locale_menu_labels(u16 *sheet) {
    u16 *image = NULL;
    const XemLocaleText *found;
    SheetPart *part;
    SheetPart *first;
    s16 *entry;
    RECT rect;
    s32 id;
    s32 width;
    s32 halfwords;
    s32 row;
    s32 column;
    s32 at_x = 0;
    s32 at_y = 0;
    s32 word;
    s16 left;
    s16 right;
    s16 top;

    if (sheet == NULL || xem_locale_language() == NULL) {
        return;
    }
    for (id = XEM_WORD_FIRST; id <= XEM_LABEL_LAST; id = id == XEM_WORD_LAST ? XEM_LABEL_FIRST : id + 1) {
        word = id <= XEM_WORD_LAST;
        entry = (s16 *)((u8 *)sheet + sheet[id + 2]);
        if (entry[0] < 1 || entry[0] > (word ? XEM_WORD_PARTS : 8)) {
            continue;
        }
        found = xem_locale_lookup((const u8 *)entry, 4 + sizeof(SheetPart) * entry[0]);
        if (found == NULL || (word && !xem_text_in_font((const u8 *)(XemUintptr)found->text))) {
            continue;
        }
        if (image == NULL) {
            image = heap_alloc(XEM_LABEL_STRIDE * XEM_LABEL_ROWS * 2, 0);
        }
        for (row = 0; row < XEM_LABEL_STRIDE * XEM_LABEL_ROWS; row++) {
            image[row] = 0;
        }
        width = xem_original_window_render_text_line((u8 *)(XemUintptr)found->text, image, XEM_LABEL_COLUMNS, 0);
        halfwords = (width + 3) / 4;
        /* A line ends short of the page's right and bottom edges: the menus
         * draw a part as a quad whose far texel is u + w and v + h in a byte
         * (sprite_sheet_draw_scaled), which at the edge wraps to 0 and shows
         * the page's row backwards. */
        if (halfwords == 0 || halfwords >= XEM_LABEL_PAGE_WIDTH) {
            continue;
        }
        if (at_x + halfwords >= XEM_LABEL_PAGE_WIDTH) {
            at_x = 0;
            at_y += XEM_LABEL_ROWS;
        }
        if (at_y + XEM_LABEL_ROWS >= 256) {
            break;
        }
        /* The line image's rows, each `halfwords` wide, one after another. */
        for (row = 0; row < XEM_LABEL_ROWS; row++) {
            for (column = 0; column < halfwords; column++) {
                image[row * halfwords + column] = image[row * XEM_LABEL_STRIDE + column];
            }
        }
        rect.x = XEM_LABEL_PAGE_X + at_x;
        rect.y = XEM_LABEL_PAGE_Y + at_y;
        rect.w = halfwords;
        rect.h = XEM_LABEL_ROWS;
        LoadImage(&rect, (u_long *)image);
        DrawSync(0); /* the transfer reads the line image, which the next label reuses */
        first = (SheetPart *)(entry + 2);
        left = right = first->x;
        top = first->y;
        for (part = first + 1; part < first + entry[0]; part++) {
            if ((s16)part->x < left) {
                left = part->x;
            }
            if ((s16)part->x > right) {
                right = part->x;
            }
            if ((s16)part->y < top) {
                top = part->y;
            }
        }
        first->u = at_x * 4;
        first->v = at_y;
        first->w = width;
        first->h = XEM_LABEL_ROWS;
        first->x = word ? right + XEM_SMALL_ADVANCE - width : left;
        first->y = top - (word ? 1 : 2);
        first->mode = 0;
        first->clut_x = XEM_LABEL_CLUT_X;
        first->clut_y = XEM_LABEL_CLUT_Y;
        first->page_x = XEM_LABEL_PAGE_X;
        first->page_y = XEM_LABEL_PAGE_Y;
        first->flip_x = 0;
        first->flip_y = 0;
        entry[0] = 1;
        at_x += halfwords;
    }
    if (image != NULL) {
        heap_free(image);
    }
}

/* The small font's cells: digits, capitals and
 * small letters from these entries, the full stop at 0x91. A letter's
 * advance in pixels, as the original words space them, 4 bits a letter
 * from A (or a), eight letters a constant (A-H, I-P, Q-X, Y-Z). They are
 * constants in the code, not a table: the port's data lies below the
 * shadow stack, and the game keeps a stack address in RAM
 * (sprite_load_image_rect), so port data would move the game's memory
 * even with no language active. */
#define XEM_SMALL_DIGITS 0x00
#define XEM_SMALL_CAPITALS 0x0A
#define XEM_SMALL_LETTERS 0x24
#define XEM_SMALL_STOP 0x91
#define XEM_SMALL_CAPITAL_ADVANCES 0x77667777, 0x77786764, 0x78776677, 0x67
#define XEM_SMALL_LETTER_ADVANCES 0x66566666, 0x66683643, 0x78666656, 0x66

static s32 xem_small_advance(u32 a, u32 b, u32 c, u32 d, s32 letter) {
    u32 eight = letter < 8 ? a : letter < 16 ? b : letter < 24 ? c : d;

    return (eight >> (4 * (letter & 7))) & 0xF;
}

/* The small font's cell for a one-byte glyph of the text and its advance,
 * or -1 for a glyph it lacks. */
static s32 xem_small_cell(u8 code, s32 *advance) {
    if (code >= 0x16 && code <= 0x1F) {
        *advance = XEM_SMALL_ADVANCE;
        return XEM_SMALL_DIGITS + code - 0x16;
    }
    if (code >= 0x20 && code <= 0x39) {
        *advance = xem_small_advance(XEM_SMALL_CAPITAL_ADVANCES, code - 0x20);
        return XEM_SMALL_CAPITALS + code - 0x20;
    }
    if (code >= 0x3D && code <= 0x56) {
        *advance = xem_small_advance(XEM_SMALL_LETTER_ADVANCES, code - 0x3D);
        return XEM_SMALL_LETTERS + code - 0x3D;
    }
    if (code == 0x14) {
        *advance = 3;
        return XEM_SMALL_STOP;
    }
    return -1;
}

/* A letter followed by i or l (narrow letters whose ink sits right of their
 * cells' left edges) comes 2 pixels closer, as the original words set them. */
static s32 xem_small_kern(u8 code, u8 next) {
    return (next == 0x45 || next == 0x48) && code != 0x45 && code != 0x48 ? -2 : 0;
}

/* Spell each stat panel word the active language translates with the
 * small font's cells. */
void xem_locale_menu_words(u16 *sheet) {
    const XemLocaleText *found;
    const u8 *text;
    SheetPart *first;
    SheetPart *part;
    s16 *entry;
    s32 id;
    s32 length;
    s32 total;
    s32 advance;
    s32 right;
    s32 x;
    s32 k;
    s32 cell;
    s32 letters;
    s32 rightmost;
    s16 y;
    SheetPart percent;

    if (sheet == NULL || xem_locale_language() == NULL) {
        return;
    }
    for (id = XEM_WORD_FIRST; id <= XEM_WORD_LAST; id++) {
        entry = (s16 *)((u8 *)sheet + sheet[id + 2]);
        if (entry[0] < 1 || entry[0] > XEM_WORD_PARTS) {
            continue;
        }
        found = xem_locale_lookup((const u8 *)entry, 4 + sizeof(SheetPart) * entry[0]);
        if (found == NULL) {
            continue;
        }
        text = (const u8 *)(XemUintptr)found->text;
        for (length = 0; length <= entry[0] && text[length] != 0; length++) {
        }
        if (length == 0 || length > entry[0]) {
            continue;
        }
        letters = text[length - 1] == 0x5A ? length - 1 : length; /* a closing % */
        for (k = 0, total = 0; k < letters && xem_small_cell(text[k], &advance) >= 0; k++) {
            total += advance + (k + 1 < letters ? xem_small_kern(text[k], text[k + 1]) : 0);
        }
        if (k < letters) {
            continue;
        }
        first = (SheetPart *)(entry + 2);
        rightmost = 0;
        for (k = 1; k < entry[0]; k++) {
            if ((s16)first[k].x > (s16)first[rightmost].x) {
                rightmost = k;
            }
        }
        percent = first[rightmost];
        right = letters < length ? (s16)percent.x : (s16)percent.x + XEM_SMALL_ADVANCE;
        x = right - total;
        y = first->y;
        for (k = 0; k < letters; k++) {
            cell = xem_small_cell(text[k], &advance);
            part = first + k;
            *part = *(SheetPart *)((s16 *)((u8 *)sheet + sheet[cell + 2]) + 2);
            part->x = x;
            part->y = y;
            x += advance + (k + 1 < letters ? xem_small_kern(text[k], text[k + 1]) : 0);
        }
        if (letters < length) {
            first[letters] = percent;
        }
        entry[0] = length;
    }
}

/* The menus' rows of single letters (in the field menu's overlay and the
 * gear shop's). A row's letters stand 8 pixels apart, a space as wide; the
 * narrow i and l take 5 and a letter before one of them 6, as the words'
 * kerning sets them. */
extern s32 menu_field_block_part_images[20];
extern s32 menu_field_block_part_x_table[20];
extern s32 menu_detail_part_images[48];
extern s32 menu_detail_part_x_table[48];
extern u16 gear_shop_gear_values_frame_images[14];
extern u16 gear_shop_gear_values_frame_x_table[14];
#define XEM_ROW_ADVANCE 8
#define XEM_ROW_NARROW_ADVANCE 5
#define XEM_TEXT_SPACE 0x10

static s32 xem_row_value(void *table, s32 size, s32 slot) {
    return size == 4 ? ((s32 *)table)[slot] : ((u16 *)table)[slot];
}

static void xem_row_store(void *table, s32 size, s32 slot, s32 value) {
    if (size == 4) {
        ((s32 *)table)[slot] = value;
    } else {
        ((u16 *)table)[slot] = (u16)value;
    }
}

/* Spell the row of `slots` letters from slot `first` of an overlay's tables
 * (a slot's sheet image in `images`, its x in `xs`, entries of `size`
 * bytes) as the active language translates it. One it translates in its own
 * font shows the picture of the stat word `word` of the same meaning (0:
 * none has it), which xem_locale_menu_labels drew, in every slot. */
void xem_locale_letter_row(void *images, void *xs, s32 size, s32 first, s32 slots, u16 *sheet, s32 word) {
    const XemLocaleText *found;
    const u8 *text;
    const s16 *entry;
    s32 k;
    s32 letters;
    s32 slot;
    s32 x;
    s32 advance;

    if (xem_locale_language() == NULL) {
        return;
    }
    found = xem_locale_lookup((const u8 *)images + size * first, size * slots);
    if (found == NULL) {
        return;
    }
    text = (const u8 *)(XemUintptr)found->text;
    if (xem_text_in_font(text)) {
        if (sheet == NULL || word == 0) {
            return;
        }
        entry = (const s16 *)((u8 *)sheet + sheet[word + 2]);
        x = xem_row_value(xs, size, first) - (s16)((const SheetPart *)(entry + 2))->x;
        for (slot = first; entry[0] == 1 && slot < first + slots; slot++) {
            xem_row_store(images, size, slot, word);
            xem_row_store(xs, size, slot, x);
        }
        return;
    }
    for (k = 0, letters = 0; text[k] != 0; k++) {
        if (text[k] != XEM_TEXT_SPACE && xem_small_cell(text[k], &advance) < 0) {
            return;
        }
        letters += text[k] != XEM_TEXT_SPACE;
    }
    if (letters == 0 || letters > slots) {
        return;
    }
    x = xem_row_value(xs, size, first);
    slot = first;
    for (k = 0; text[k] != 0; k++) {
        if (text[k] == XEM_TEXT_SPACE) {
            x += XEM_ROW_ADVANCE;
            continue;
        }
        xem_row_store(images, size, slot, xem_small_cell(text[k], &advance));
        xem_row_store(xs, size, slot, x);
        slot++;
        x += text[k] == 0x45 || text[k] == 0x48 ? XEM_ROW_NARROW_ADVANCE : XEM_ROW_ADVANCE + xem_small_kern(text[k], text[k + 1]);
    }
    for (; slot < first + slots; slot++) {
        xem_row_store(images, size, slot, xem_row_value(images, size, slot - 1));
        xem_row_store(xs, size, slot, xem_row_value(xs, size, slot - 1));
    }
}

static u16 *xem_menu_sheet(void) {
    return menu_state_current != 0 ? (u16 *)(XemUintptr)XEM_U32(menu_state_current + XEM_MENU_SHEET) : NULL;
}

void menu_load_resources(void) {
    xem_original_menu_load_resources();
    xem_locale_menu_labels(xem_menu_sheet());
    xem_locale_menu_words(xem_menu_sheet());
    xem_locale_letter_row(menu_field_block_part_images, menu_field_block_part_x_table, 4, 10, 8, NULL, 0);
    xem_locale_letter_row(menu_detail_part_images, menu_detail_part_x_table, 4, 5, 8, NULL, 0);
    xem_locale_letter_row(menu_detail_part_images, menu_detail_part_x_table, 4, 24 + 5, 8, NULL, 0);
}

void item_shop_load_resources(void) {
    xem_original_item_shop_load_resources();
    xem_locale_menu_labels(xem_menu_sheet());
    xem_locale_menu_words(xem_menu_sheet());
}

void gear_shop_load_resources(void) {
    xem_original_gear_shop_load_resources();
    xem_locale_menu_labels(xem_menu_sheet());
    xem_locale_menu_words(xem_menu_sheet());
    xem_locale_letter_row(gear_shop_gear_values_frame_images, gear_shop_gear_values_frame_x_table, 2, 3, 4, xem_menu_sheet(), XEM_WORD_FUEL);
    xem_locale_letter_row(gear_shop_gear_values_frame_images, gear_shop_gear_values_frame_x_table, 2, 8, 6, xem_menu_sheet(), XEM_WORD_WEIGHT);
}

void member_change_load_resources(void) {
    xem_original_member_change_load_resources();
    xem_locale_menu_labels(xem_menu_sheet());
    xem_locale_menu_words(xem_menu_sheet());
}

void name_entry_load_resources(void) {
    xem_original_name_entry_load_resources();
    xem_locale_menu_labels(xem_menu_sheet());
    xem_locale_menu_words(xem_menu_sheet());
}
