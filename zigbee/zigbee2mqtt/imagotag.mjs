// Zigbee2MQTT converter for the SES-imagotag V300 5.9" tag (board RFRTx035B, firmware from this repo).
//
// The MQTT keys, the LZ4 image format and parts of the upload code follow ZBee437
// (https://github.com/steanlab/ZBee437, MIT). `climate` is new: it sends only numbers (about 300 B)
// and the tag draws the charts itself. line1..line4 are drawn here and sent as an image (a few KB).

import {inflateRawSync} from 'node:zlib';
import * as m from 'zigbee-herdsman-converters/lib/modernExtend';
import * as exposes from 'zigbee-herdsman-converters/lib/exposes';
import {Zcl} from 'zigbee-herdsman';
import loggerModule from 'zigbee-herdsman-converters/lib/logger';

const e = exposes.presets;
const ea = exposes.access;

const CLUSTER = 'manuSpecificImagotagPanel';
const CLUSTER_ID = 0xFC00;

// Landscape, panel ribbon on the right. One panel line is one column of the image.
const WIDTH = 720;
const HEIGHT = 256;
const LINE_BYTES = HEIGHT / 4;
const PACKED_BYTES = WIDTH * LINE_BYTES;
const PIXELS = WIDTH * HEIGHT;
const MAX_BYTES = 61440;
const CHUNK = 52;

const BLACK = 0;
const WHITE = 1;
const YELLOW = 2;
const RED = 3;

const ROTATIONS = ['0', '90', '180', '270'];
const ACCENTS = ['normal', 'red', 'yellow'];
const LAYOUTS = ['classic', 'custom', 'climate'];
const STATUS = {
    0: 'ok',
    1: 'refreshing',
    2: 'low_battery_skip',
    3: 'busy_timeout',
    6: 'image_error',
    7: 'panel_unknown',
};
const COLORS = {0: 'unknown', 1: 'black_white', 2: 'black_white_red', 3: 'black_white_yellow_red'};
const LINE_KEYS = ['line1', 'line2', 'line3', 'line4'];
const TEXT_KEYS = [...LINE_KEYS, 'accent', 'invert', 'rotation', 'layout'];
const MAX_TEXT = 120;

const say = (text) => loggerModule.logger.info(`imagotag: ${text}`, 'zhc:imagotag');
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// ---------------------------------------------------------------- compression

const CRC_TABLE = Uint32Array.from({length: 256}, (_, i) => {
    let c = i;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xEDB88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
});

export function crc32(bytes) {
    let c = 0xFFFFFFFF;
    for (const byte of bytes) c = CRC_TABLE[(c ^ byte) & 0xFF] ^ (c >>> 8);
    return (c ^ 0xFFFFFFFF) >>> 0;
}

function xorLines(packed) {
    const out = Buffer.from(packed);
    for (let i = LINE_BYTES; i < packed.length; i++) out[i] = packed[i] ^ packed[i - LINE_BYTES];
    return out;
}

// LZ4 block sequences, 2048 B window.
function lzCompress(src) {
    const len = src.length;
    const head = new Int32Array(4096).fill(-1);
    const out = [];
    const hash = (i) => Math.imul(src.readInt32LE(i), 0x9E3779B1) >>> 20;
    const pushLen = (n) => {
        for (; n >= 255; n -= 255) out.push(255);
        out.push(n);
    };
    const sequence = (from, to, match) => {
        const literals = to - from;
        out.push((Math.min(literals, 15) << 4) | (match ? Math.min(match.length - 4, 15) : 0));
        if (literals >= 15) pushLen(literals - 15);
        for (let i = from; i < to; i++) out.push(src[i]);
        if (match) {
            out.push(match.offset & 0xFF, match.offset >> 8);
            if (match.length - 4 >= 15) pushLen(match.length - 4 - 15);
        }
    };
    let anchor = 0;
    let pos = 0;
    while (pos + 4 <= len) {
        const h = hash(pos);
        const candidate = head[h];
        head[h] = pos;
        if (candidate < 0 || pos - candidate > 2048 || src.readInt32LE(candidate) !== src.readInt32LE(pos)) {
            pos++;
            continue;
        }
        let length = 4;
        while (pos + length < len && src[candidate + length] === src[pos + length]) length++;
        sequence(anchor, pos, {offset: pos - candidate, length});
        for (let i = pos + 1; i < pos + length && i + 4 <= len; i++) head[hash(i)] = i;
        pos += length;
        anchor = pos;
    }
    if (anchor < len) sequence(anchor, len, null);
    return Buffer.from(out);
}

// Picks the shorter of the two formats.
export function encode(packed) {
    const plain = lzCompress(packed);
    const xored = lzCompress(xorLines(packed));
    return xored.length < plain.length ? {format: 2, payload: xored} : {format: 1, payload: plain};
}

// Image with 1 byte per pixel (row by row) -> panel layout. For 90 and 270 the image is 256x720.
export function pack(pixels, rotation) {
    const out = Buffer.alloc(PACKED_BYTES);
    for (let line = 0; line < WIDTH; line++) {
        for (let p = 0; p < HEIGHT; p++) {
            let at;
            if (rotation === '90') at = line * HEIGHT + p;
            else if (rotation === '270') at = (WIDTH - 1 - line) * HEIGHT + (HEIGHT - 1 - p);
            else if (rotation === '180') at = (HEIGHT - 1 - p) * WIDTH + line;
            else at = p * WIDTH + (WIDTH - 1 - line);
            out[line * LINE_BYTES + (p >> 2)] |= (pixels[at] & 3) << (6 - 2 * (p & 3));
        }
    }
    return out;
}

// ------------------------------------------------------------------- text

let fonts;
function loadFonts() {
    fonts ??= FONT.sizes.map(({height, advance, data}) => {
        const bits = inflateRawSync(Buffer.from(data, 'base64'));
        const glyphs = new Map();
        let at = 0;
        Array.from(FONT.chars).forEach((char, index) => {
            const width = advance[index];
            const stride = (width + 7) >> 3;
            glyphs.set(char, {width, stride, bits: bits.subarray(at, at + stride * height)});
            at += stride * height;
        });
        return {height, glyphs};
    }).reverse();
    return fonts;
}

function glyphOf(font, char) {
    return font.glyphs.get(char) ??
        font.glyphs.get(char.normalize('NFD')[0]) ??
        font.glyphs.get('\uFFFD');
}

const widthOf = (font, text) => Array.from(text).reduce((sum, char) => sum + glyphOf(font, char).width, 0);

// Splits into rows, null if a single word doesn't fit. Values ("38 %") are never split.
function wrap(font, text, width, whole) {
    const rows = [];
    let row = '';
    for (const word of whole ? [text] : text.split(' ')) {
        if (widthOf(font, word) > width) return null;
        const longer = row ? `${row} ${word}` : word;
        if (widthOf(font, longer) <= width) {
            row = longer;
        } else {
            rows.push(row);
            row = word;
        }
    }
    return [...rows, row];
}

// The largest font that fits the box.
function fit(text, width, height, whole = false) {
    const all = loadFonts();
    for (const font of all) {
        const rows = wrap(font, text, width, whole);
        if (rows && rows.length * font.height <= height) return {font, rows};
    }
    const font = all.at(-1);
    let short = Array.from(text);
    while (short.length > 1 && widthOf(font, `${short.join('')}…`) > width) short = short.slice(0, -1);
    return {font, rows: [`${short.join('').trimEnd()}…`]};
}

export function renderText({lines, accent, invert, rotation}) {
    const portrait = rotation === '90' || rotation === '270';
    const width = portrait ? HEIGHT : WIDTH;
    const height = portrait ? WIDTH : HEIGHT;
    const paper = invert ? BLACK : WHITE;
    const ink = invert ? WHITE : BLACK;
    // A panel without yellow draws it as red, a black and white one as black.
    const strong = {red: RED, yellow: YELLOW}[accent] ?? ink;
    const pixels = Buffer.alloc(PIXELS, paper);

    const draw = ({font, rows}, left, top, boxWidth, boxHeight, align, color) => {
        let y = top + Math.max(0, (boxHeight - rows.length * font.height) >> 1);
        for (const row of rows) {
            let x = align === 'right' ? left + boxWidth - widthOf(font, row) : left;
            for (const char of row) {
                const glyph = glyphOf(font, char);
                for (let gy = 0; gy < font.height && y + gy < height; gy++) {
                    for (let gx = 0; gx < glyph.width && x + gx < width; gx++) {
                        if (glyph.bits[gy * glyph.stride + (gx >> 3)] & (0x80 >> (gx & 7))) {
                            pixels[(y + gy) * width + x + gx] = color;
                        }
                    }
                }
                x += glyph.width;
            }
            y += font.height;
        }
    };

    const used = lines.map((text) => String(text ?? '').replace(/\s+/g, ' ').trim()).filter(Boolean);
    const margin = 14;
    const gap = 16;
    const inner = width - 2 * margin;
    const rowHeight = Math.min(Math.floor((height - 8) / Math.max(used.length, 1)), portrait ? 180 : height);
    const first = (height - rowHeight * used.length) >> 1;
    used.forEach((text, index) => {
        const top = first + index * rowHeight;
        const split = text.indexOf('|');
        if (index > 0) pixels.fill(ink, (top - 1) * width + margin, (top - 1) * width + width - margin);
        if (split < 0) {
            draw(fit(text, inner, rowHeight), margin, top, inner, rowHeight, 'left', index === 0 ? strong : ink);
            return;
        }
        const value = fit(text.slice(split + 1).trim(), Math.floor(inner * 0.6), rowHeight, true);
        const valueWidth = Math.max(...value.rows.map((row) => widthOf(value.font, row)));
        const label = fit(text.slice(0, split).trim(), inner - valueWidth - gap, rowHeight);
        draw(label, margin, top, inner, rowHeight, 'left', ink);
        draw(value, margin, top, inner, rowHeight, 'right', strong);
    });
    return pixels;
}

// ------------------------------------------------------------ climate screen
//
// Byte layout: tag-core/src/climate.rs.

const FORMAT_CLIMATE = 3;
const CLIMATE_SENSORS = 5;
const CLIMATE_POINTS = 48;
const CLIMATE_NAME_BYTES = 24;
// A chart always covers at least this many degrees, so it doesn't blow up noise.
const CLIMATE_MIN_SPAN = 2;
const NO_VALUE = -32768;
const GAP = 255;

function number(value) {
    if (value === null || value === undefined || value === '') return null;
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : null;
}

const tenths = (value) => (value === null ? NO_VALUE : Math.max(-999, Math.min(999, Math.round(value * 10))));

function shortName(value) {
    let name = String(value ?? '').replace(/\s+/g, ' ').trim();
    while (Buffer.byteLength(name) > CLIMATE_NAME_BYTES) name = Array.from(name).slice(0, -1).join('');
    return Buffer.from(name);
}

// History [[minutes ago, value], ...] -> averages in equal steps, null = no data.
function buckets(history, minutes) {
    const sums = Array.from({length: CLIMATE_POINTS}, () => [0, 0]);
    for (const [ago, value] of history) {
        const at = Math.min(CLIMATE_POINTS - 1, Math.floor((1 - ago / minutes) * CLIMATE_POINTS));
        sums[at][0] += value;
        sums[at][1]++;
    }
    const means = sums.map(([sum, count]) => (count ? sum / count : null));
    // A single hole (like an HA restart) doesn't break the line, a longer one stays a gap.
    return means.map((value, at) =>
        value ?? (means[at - 1] != null && means[at + 1] != null ? (means[at - 1] + means[at + 1]) / 2 : null));
}

export function encodeClimate(climate) {
    const sensors = climate?.sensors;
    if (!Array.isArray(sensors) || sensors.length < 1 || sensors.length > CLIMATE_SENSORS) {
        throw new Error(`climate: needs a sensors list with 1 to ${CLIMATE_SENSORS} entries`);
    }
    const hours = Math.max(1, Math.min(168, Math.round(number(climate.hours) ?? 24)));
    const [, hour, minute] = /^(\d{1,2}):(\d{2})/.exec(climate.time ?? '') ?? [];
    const clock = hour === undefined ? 0xFFFF : Number(hour) * 60 + Number(minute);
    const parts = [Buffer.from([
        2, String(climate.rotation) === '180' ? 1 : 0, sensors.length, CLIMATE_POINTS, clock & 0xFF, clock >> 8, hours, 0,
    ])];
    for (const sensor of sensors) {
        const now = number(sensor.value);
        const humidity = number(sensor.humidity);
        const history = (Array.isArray(sensor.history) ? sensor.history : [])
            .map((entry) => [number(entry?.[0]), number(entry?.[1])])
            .filter(([ago, value]) => ago !== null && value !== null && ago >= 0 && ago <= hours * 60);
        // No history means no chart, minimum or maximum.
        const charted = history.length > 1;
        if (now !== null) history.push([0, now]);
        const values = history.map(([, value]) => value);
        const low = charted ? Math.min(...values) : null;
        const high = charted ? Math.max(...values) : null;

        const above = (value, limit) => value !== null && number(limit) !== null && value > number(limit);
        const below = (value, limit) => value !== null && number(limit) !== null && value < number(limit);
        const flags = (above(now, sensor.max) || below(now, sensor.min) ? 1 : 0) | (above(humidity, sensor.max_humidity) ? 2 : 0);

        const name = shortName(sensor.name);
        const fixed = Buffer.alloc(10);
        fixed.writeInt16LE(tenths(now), 0);
        fixed.writeInt16LE(tenths(low), 2);
        fixed.writeInt16LE(tenths(high), 4);
        fixed[6] = humidity === null ? 255 : Math.max(0, Math.min(100, Math.round(humidity)));
        fixed[7] = flags;

        const means = buckets(history, hours * 60);
        // The chart ends with the current value, same as the big number.
        if (now !== null) means[CLIMATE_POINTS - 1] = now;
        const known = means.filter((value) => value !== null);
        let bottom = Math.min(...known);
        let span = Math.max(...known) - bottom;
        if (span < CLIMATE_MIN_SPAN) {
            bottom -= (CLIMATE_MIN_SPAN - span) / 2;
            span = CLIMATE_MIN_SPAN;
        }
        const scale = (value) => Math.round(((value - bottom) / span) * 254);
        const points = means.map((value) => (value === null || !charted ? GAP : scale(value)));
        // Limits in chart scale: the tag paints the parts below min and above max red.
        const byte = (value) => Math.max(0, Math.min(255, value));
        const [min, max] = [number(sensor.min), number(sensor.max)];
        fixed[8] = min === null || !charted ? 0 : byte(scale(min));
        fixed[9] = max === null || !charted ? 255 : byte(scale(max) + 1);
        parts.push(Buffer.from([name.length]), name, fixed, Buffer.from(points));
    }
    return Buffer.concat(parts);
}

// ----------------------------------------------------------------- upload
//
// The tag asks its router for data every 5 s, and almost non-stop after imgBegin. One image at a time,
// a newer one replaces the older. A lost packet is sent again, the tag recognises repeats.

const LIMIT_MS = 20 * 60 * 1000;
const KNOCK = {sendPolicy: 'immediate', timeout: 10000, disableRecovery: true};
const FAST = {sendPolicy: 'immediate', timeout: 5000, disableRecovery: true};
const DATA_ATTEMPTS = 12;
const uploads = new Map();

export async function upload(entity, payload, format, show, key) {
    uploads.get(key)?.cancel();
    const job = {cancelled: false};
    const cancelled = new Promise((_, reject) => {
        job.cancel = () => {
            job.cancelled = true;
            reject(new Error('imagotag: replaced by a newer image'));
        };
    });
    cancelled.catch(() => {});
    uploads.set(key, job);

    const started = Date.now();
    const seconds = () => Math.round((Date.now() - started) / 1000);
    const run = (promise) => {
        promise.catch(() => {});
        return Promise.race([promise, cancelled]);
    };
    const command = async (name, data) => {
        for (let attempt = 1; ; attempt++) {
            try {
                return await run(entity.command(CLUSTER, name, data, attempt <= 3 ? FAST : KNOCK));
            } catch (error) {
                // StatusError = the tag said no, sending the same packet again won't help.
                if (job.cancelled || error instanceof Zcl.StatusError || attempt >= DATA_ATTEMPTS) throw error;
            }
        }
    };

    try {
        for (let round = 1; ; round++) {
            let offset = -1;
            try {
                await run(entity.command(CLUSTER, 'imgBegin', {length: payload.length, crc32: crc32(payload), format}, KNOCK));
                for (offset = 0; offset < payload.length; offset += CHUNK) {
                    await command('imgData', {offset, data: Array.from(payload.subarray(offset, offset + CHUNK))});
                }
                await command('imgEnd', {show: show ? 1 : 0});
                say(`image of ${payload.length} B arrived after ${seconds()} s`);
                return;
            } catch (error) {
                if (job.cancelled) throw error;
                const reason = error?.message ?? 'no answer';
                if (offset >= 0 || round % 10 === 1) {
                    say(`stopped at ${Math.max(offset, 0)}/${payload.length} B, attempt ${round}: ${reason}`);
                }
                if (Date.now() - started > LIMIT_MS) {
                    throw new Error(`imagotag: could not send the image in ${seconds()} s (${reason})`);
                }
                // Less often after a few minutes of silence, to spare the network.
                await run(pause(Date.now() - started > 3 * 60 * 1000 ? 13000 : 300));
            }
        }
    } finally {
        if (uploads.get(key) === job) uploads.delete(key);
    }
}

async function sendPacked(entity, meta, packed, show) {
    const {payload, format} = encode(packed);
    await upload(entity, payload, format, show, keyOf(entity, meta));
}

const keyOf = (entity, meta) => meta?.device?.ieeeAddr ?? entity.deviceIeeeAddress ?? 'panel';

const isTrue = (value) => value === true || value === 1 || ['true', '1', 'on'].includes(String(value).toLowerCase());

const pick = (list, value, fallback) => (list.includes(String(value)) ? String(value) : fallback);

// --------------------------------------------------------------- Zigbee2MQTT

const READABLE = {
    panel_status: 'panelStatus',
    panel_temp: 'panelTempRaw',
    panel_timeouts: 'panelTimeouts',
    refresh_seq: 'refreshSeq',
    panel_colors: 'panelColors',
    panel_type: 'panelType',
    voltage: 'batteryMv',
};

export const fromZigbee = [
    {
        cluster: CLUSTER,
        type: ['attributeReport', 'readResponse'],
        convert: (_model, msg, _publish, _options, meta) => {
            const data = msg.data;
            const result = {};
            if (data.panelStatus !== undefined) result.panel_status = STATUS[data.panelStatus] ?? `error_${data.panelStatus}`;
            if (data.panelTempRaw !== undefined) {
                const signed = data.panelTempRaw > 0x7FFF ? data.panelTempRaw - 0x10000 : data.panelTempRaw;
                result.panel_temp = Math.round((signed / 256) * 10) / 10;
            }
            if (data.panelTimeouts !== undefined) result.panel_timeouts = data.panelTimeouts;
            if (data.refreshSeq !== undefined) result.refresh_seq = data.refreshSeq;
            if (data.panelColors !== undefined) result.panel_colors = COLORS[data.panelColors] ?? 'unknown';
            if (data.panelType !== undefined) result.panel_type = String(data.panelType);
            if (data.batteryMv !== undefined) result.voltage = data.batteryMv;
            if (data.tapCount !== undefined) {
                // Periodic reports repeat the same value, and it's 0 after a restart.
                const before = meta?.state?.tap_count;
                if (data.tapCount !== 0 && data.tapCount !== before) result.action = 'nfc_tap';
                result.tap_count = data.tapCount;
            }
            return Object.keys(result).length ? result : undefined;
        },
    },
];

export const toZigbee = [
    {
        key: TEXT_KEYS,
        convertSet: async (entity, key, value, meta) => {
            const message = meta.message ?? {[key]: value};
            // An image in the same message wins, custom_image reads rotation then.
            if (message.custom_image !== undefined || message.climate !== undefined) return {};
            const present = TEXT_KEYS.filter((name) => message[name] !== undefined);
            if (present.length > 0 && present[0] !== key) return;

            const now = {...meta.state, ...message, [key]: value};
            if (['custom', 'climate'].includes(message.layout) && !LINE_KEYS.some((name) => message[name] !== undefined)) {
                await entity.command(CLUSTER, 'imgShow', {}, KNOCK);
                return {state: {layout: message.layout}};
            }
            const state = {
                layout: 'classic',
                accent: pick(ACCENTS, now.accent, 'normal'),
                invert: isTrue(now.invert),
                rotation: pick(ROTATIONS, now.rotation, '0'),
            };
            for (const name of LINE_KEYS) state[name] = Array.from(String(now[name] ?? '')).slice(0, MAX_TEXT).join('');
            const pixels = renderText({...state, lines: LINE_KEYS.map((name) => state[name])});
            await sendPacked(entity, meta, pack(pixels, state.rotation), true);
            return {state};
        },
        // Only Zigbee2MQTT knows the text, there is nothing to read from the tag.
    },
    {
        key: ['custom_image'],
        convertSet: async (entity, _key, value, meta) => {
            let options = value;
            if (typeof value === 'string') {
                const text = value.trim();
                options = text.startsWith('{') ? JSON.parse(text) : {data: text};
            }
            if (!options || typeof options.data !== 'string') {
                throw new Error('custom_image: needs base64 text or JSON {"data": "..."}');
            }
            const raw = Buffer.from(options.data, 'base64');
            const show = options.show !== false;
            if (options.compressed) {
                const format = options.format ?? 2;
                if (format !== 1 && format !== 2) throw new Error('custom_image: format has to be 1 or 2');
                if (raw.length === 0 || raw.length > MAX_BYTES) {
                    throw new Error(`custom_image: ${raw.length} B, allowed 1-${MAX_BYTES} B`);
                }
                await upload(entity, raw, format, show, keyOf(entity, meta));
            } else if (raw.length === PACKED_BYTES) {
                await sendPacked(entity, meta, raw, show);
            } else if (raw.length === PIXELS) {
                const wanted = options.rotation ?? meta.message?.rotation ?? meta.state?.rotation;
                await sendPacked(entity, meta, pack(raw, pick(ROTATIONS, wanted, '0')), show);
            } else {
                throw new Error(
                    `custom_image: ${raw.length} B, should be ${PIXELS} (720x256, one byte per pixel) or ${PACKED_BYTES} (packed)`,
                );
            }
            return show ? {state: {layout: 'custom'}} : {};
        },
    },
    {
        key: ['climate'],
        convertSet: async (entity, _key, value, meta) => {
            const climate = typeof value === 'string' ? JSON.parse(value) : value;
            await upload(entity, encodeClimate(climate), FORMAT_CLIMATE, true, keyOf(entity, meta));
            return {state: {layout: 'climate'}};
        },
    },
    {
        key: ['redraw'],
        convertSet: async (entity) => {
            await entity.command(CLUSTER, 'imgShow', {}, KNOCK);
        },
    },
    {
        key: Object.keys(READABLE),
        convertGet: async (entity, key) => {
            await entity.read(CLUSTER, [READABLE[key]], KNOCK);
        },
    },
];

function panel() {
    const text = (name) =>
        e.text(name, ea.STATE_SET).withDescription('Text or "Label|Value". A change redraws the screen (20-50 s).');
    return {
        isModernExtend: true,
        fromZigbee,
        toZigbee,
        exposes: [
            ...LINE_KEYS.map(text),
            e.enum('accent', ea.STATE_SET, ACCENTS).withDescription('Colour of the first line and of values'),
            e.binary('invert', ea.STATE_SET, true, false).withDescription('Black background'),
            e.enum('rotation', ea.STATE_SET, ROTATIONS).withDescription('Rotation in degrees'),
            e.enum('layout', ea.STATE_SET, LAYOUTS).withDescription('classic = text lines, custom and climate = last screen'),
            e.text('custom_image', ea.SET).withDescription('Base64 image or JSON {data, rotation, show, compressed, format}'),
            e.text('climate', ea.SET).withDescription('Climate screen, JSON {time, hours, rotation, sensors}, sent by the automation'),
            e.enum('redraw', ea.SET, ['redraw']).withDescription('Draw the stored image again'),
            e.action(['nfc_tap']),
            e.enum('panel_status', ea.STATE_GET, Object.values(STATUS)).withCategory('diagnostic').withDescription('Result of the last refresh'),
            e.numeric('refresh_seq', ea.STATE_GET).withCategory('diagnostic').withDescription('Goes up with every image drawn'),
            e.numeric('panel_temp', ea.STATE_GET).withUnit('°C').withCategory('diagnostic').withDescription('Chip temperature'),
            e.numeric('panel_timeouts', ea.STATE_GET).withCategory('diagnostic').withDescription('How many times the panel timed out'),
            e.enum('panel_colors', ea.STATE_GET, Object.values(COLORS)).withCategory('diagnostic').withDescription('Panel colours, read from its own memory'),
            e.text('panel_type', ea.STATE_GET).withCategory('diagnostic').withDescription('Panel type'),
            e.numeric('voltage', ea.STATE_GET).withUnit('mV').withCategory('diagnostic').withDescription('Battery voltage'),
        ],
        configure: [
            async (device, coordinatorEndpoint) => {
                const endpoint = device.getEndpoint(1);
                await endpoint.bind(CLUSTER, coordinatorEndpoint);
                const report = (attribute, minimumReportInterval, maximumReportInterval, reportableChange) =>
                    ({attribute, minimumReportInterval, maximumReportInterval, reportableChange});
                await endpoint.configureReporting(CLUSTER, [
                    report('panelStatus', 0, 21600, 1),
                    report('refreshSeq', 0, 21600, 1),
                    report('tapCount', 0, 21600, 1),
                    report('panelTempRaw', 600, 3600, 256),
                    report('batteryMv', 600, 21600, 20),
                ]);
                await endpoint.read(CLUSTER, ['panelStatus', 'refreshSeq', 'panelColors', 'batteryMv', 'panelTempRaw']);
                await endpoint.read(CLUSTER, ['panelType']);
            },
        ],
    };
}

const attribute = (name, ID, type) => ({name, ID, type});

export default {
    fingerprint: [{modelID: 'RFRTx035B', manufacturerName: 'imagotag'}],
    model: 'RFRTx035B',
    vendor: 'SES-imagotag',
    description: 'E-paper shelf label 5.9" 720x256 (Zigbee firmware)',
    // .zigbee files: tools/tag.py pack
    ota: true,
    extend: [
        m.deviceAddCustomCluster(CLUSTER, {
            name: CLUSTER,
            ID: CLUSTER_ID,
            attributes: {
                panelTimeouts: attribute('panelTimeouts', 0x0005, Zcl.DataType.UINT8),
                panelTempRaw: attribute('panelTempRaw', 0x0007, Zcl.DataType.UINT16),
                refreshSeq: attribute('refreshSeq', 0x000B, Zcl.DataType.UINT16),
                panelStatus: attribute('panelStatus', 0x000C, Zcl.DataType.UINT8),
                panelColors: attribute('panelColors', 0x0010, Zcl.DataType.UINT8),
                shownCrc: attribute('shownCrc', 0x0011, Zcl.DataType.UINT32),
                tapCount: attribute('tapCount', 0x0012, Zcl.DataType.UINT16),
                panelType: attribute('panelType', 0x0013, Zcl.DataType.CHAR_STR),
                batteryMv: attribute('batteryMv', 0x0014, Zcl.DataType.UINT16),
            },
            commands: {
                imgBegin: {
                    name: 'imgBegin',
                    ID: 0x10,
                    parameters: [
                        {name: 'length', type: Zcl.DataType.UINT32},
                        {name: 'crc32', type: Zcl.DataType.UINT32},
                        {name: 'format', type: Zcl.DataType.UINT8},
                    ],
                },
                imgData: {
                    name: 'imgData',
                    ID: 0x11,
                    parameters: [
                        {name: 'offset', type: Zcl.DataType.UINT32},
                        {name: 'data', type: Zcl.BuffaloZclDataType.LIST_UINT8},
                    ],
                },
                imgEnd: {name: 'imgEnd', ID: 0x12, parameters: [{name: 'show', type: Zcl.DataType.UINT8}]},
                imgAbort: {name: 'imgAbort', ID: 0x13, parameters: []},
                imgShow: {name: 'imgShow', ID: 0x14, parameters: []},
            },
            commandsResponse: {},
        }),
        // Before m.battery(), which also takes over reading "voltage" but only knows it in 100 mV steps.
        panel(),
        m.battery({percentage: true, voltage: false}),
        m.identify(),
    ],
};

// DejaVu Sans Condensed Bold (free Bitstream Vera / DejaVu licence), tools/generate_splash_font.ps1
const FONT = {"chars":" !\"#$%\u0026\u0027()*+,-./0123456789:;\u003c=\u003e?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~ĄĆĘŁŃÓŚŹŻąćęłńóśźż°²³µ·×–…€←↑→↓•�","sizes":[{"height":29,"advance":[8,10,11,18,15,22,19,7,10,10,11,18,8,9,8,8,15,15,15,15,15,15,15,15,15,15,9,9,18,18,18,13,22,17,16,16,18,15,15,18,18,8,8,17,14,21,18,18,16,18,17,16,15,18,17,24,17,16,16,10,8,10,18,11,11,15,15,13,15,15,9,15,15,7,7,14,7,22,15,15,15,15,11,13,10,15,14,20,14,14,13,15,8,15,18,17,16,15,14,18,18,16,16,16,15,13,15,8,15,15,13,13,13,11,9,9,16,8,18,11,22,15,18,18,18,18,14,24],"data":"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"},{"height":44,"advance":[11,15,17,27,23,32,28,10,15,15,17,27,12,13,12,12,23,23,23,23,23,23,23,23,23,23,13,13,27,27,27,19,32,25,25,24,27,22,22,27,27,12,12,25,21,32,27,28,24,28,25,23,22,26,25,36,25,23,23,15,12,15,27,16,16,22,23,19,23,22,14,23,23,11,11,22,11,34,23,22,23,23,16,19,15,23,21,30,21,21,19,23,12,23,27,25,24,22,21,27,28,23,23,23,22,19,22,12,23,22,19,19,19,16,14,14,24,12,27,16,32,23,27,27,27,27,21,36],"data":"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"},{"height":68,"advance":[18,23,26,42,35,50,44,15,23,23,26,42,19,21,19,18,35,35,35,35,35,35,35,35,35,35,20,20,42,42,42,29,50,39,38,37,42,34,34,41,42,19,19,39,32,50,42,43,37,43,39,36,34,41,39,56,39,36,37,23,18,23,42,25,25,34,36,30,36,34,22,36,36,17,17,33,17,52,36,35,36,36,25,30,24,36,33,47,32,33,29,36,18,36,42,39,37,34,32,42,43,36,37,37,34,30,34,19,36,35,30,29,29,25,22,22,37,19,42,25,50,35,42,42,42,42,32,56],"data":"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"},{"height":106,"advance":[28,36,41,66,55,79,69,24,36,36,41,66,30,33,30,29,55,55,55,55,55,55,55,55,55,55,32,32,66,66,66,46,79,61,60,58,66,54,54,65,66,29,29,61,50,79,66,67,58,67,61,57,54,64,61,87,61,57,57,36,29,36,66,40,40,53,57,47,57,54,34,57,56,27,27,53,27,82,56,54,57,57,39,47,38,56,52,73,51,52,46,56,29,56,66,61,58,54,51,66,67,57,57,57,53,47,54,29,56,54,47,46,46,40,35,35,58,30,66,40,79,55,66,66,66,66,51,88],"data":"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"}]};
