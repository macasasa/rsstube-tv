'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { parseDevices, deviceList, isSkipped, decode, Pad, EVENT_SIZE, parseVirtualPads, describe, buttonFamily, shortName } = require('../core/gamepads');

// As /proc/bus/input/devices reads in Game Mode with two controllers: the physical
// ones Steam plays through its own virtual pads, those pads, and things that aren't
// joysticks at all.
const DEVICES = `I: Bus=0003 Vendor=28de Product=1205 Version=0111
N: Name="Valve Software Steam Controller"
P: Phys=usb-0000:04:00.4-3/input0
S: Sysfs=/devices/pci0000:00/0000:00:08.1/0000:04:00.4/usb3/3-3/3-3:1.0/0003:28DE:1205.0001/input/input5
U: Uniq=
H: Handlers=event5 js0
B: EV=b
B: KEY=7cdb000000000000 0 0 0 0

I: Bus=0003 Vendor=28de Product=11ff Version=0001
N: Name="Steam Virtual Gamepad"
P: Phys=
S: Sysfs=/devices/virtual/input/input20
U: Uniq=
H: Handlers=event18 js1
B: EV=20000b
B: KEY=7cdb000000000000 0 0 0 0

I: Bus=0003 Vendor=28de Product=11ff Version=0001
N: Name="Steam Virtual Gamepad"
P: Phys=
S: Sysfs=/devices/virtual/input/input21
U: Uniq=
H: Handlers=js2 event19
B: EV=20000b
B: KEY=7cdb000000000000 0 0 0 0

I: Bus=0003 Vendor=05ac Product=8106 Version=0110
N: Name="Virtual USB Digitizer"
S: Sysfs=/devices/pci0000:00/usb1/1-2/input/input2
H: Handlers=mouse0 event2 js0
B: EV=1f
B: KEY=70000 0 0 0 0
B: ABS=10000000003

I: Bus=0003 Vendor=046d Product=c52b Version=0111
N: Name="Logitech USB Receiver"
S: Sysfs=/devices/pci0000:00/usb1/1-2/input/input3
H: Handlers=sysrq kbd leds event3
`;

const event = (type, code, value) => {
  const buffer = Buffer.alloc(EVENT_SIZE);
  buffer.writeUInt16LE(type, 16);
  buffer.writeUInt16LE(code, 18);
  buffer.writeInt32LE(value, 20);
  return buffer;
};
const feed = (pad, ...events) => { for (const item of decode(Buffer.concat(events)).events) pad.feed(item); return pad.actions(); };

test('gamepads: only joysticks with a gamepad\'s A button are read (not a tablet), each by its event node and its own sysfs path', () => {
  const devices = parseDevices(DEVICES);
  assert.deepEqual(devices.map((device) => [device.name, device.vendor, device.product, device.event]), [
    ['Valve Software Steam Controller', '28de', '1205', 'event5'],
    ['Steam Virtual Gamepad', '28de', '11ff', 'event18'],
    ['Steam Virtual Gamepad', '28de', '11ff', 'event19']
  ]);
  assert.notEqual(devices[1].id, devices[2].id, 'two pads with one name are two pads');
  assert.deepEqual(parseDevices(''), []);
});

test('gamepads: the controllers Steam asks games to skip are skipped, as SDL reads its lists', () => {
  assert.deepEqual([...deviceList('0x28DE/0x1205,0x45e/0x28e, nonsense')], ['28de/1205', '045e/028e']);
  assert.equal(deviceList(''), null);
  const [physical, virtual] = parseDevices(DEVICES);
  const env = { SDL_GAMECONTROLLER_IGNORE_DEVICES: '0x28de/0x1205' };
  assert.ok(isSkipped(physical, env));
  assert.ok(!isSkipped(virtual, env));
  assert.ok(!isSkipped(physical, {}), 'outside Steam every controller counts');
  assert.ok(isSkipped(physical, { SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT: '0x28de/0x11ff' }), 'a list of the only ones to keep');
  assert.ok(!isSkipped(virtual, { SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT: '0x28de/0x11ff' }));
});

test('gamepads: events are read whole, and a part of one waits for the rest', () => {
  const two = Buffer.concat([event(1, 0x130, 1), event(0, 0, 0)]);
  const { events, rest } = decode(Buffer.concat([two, two.subarray(0, 10)]));
  assert.deepEqual(events.map((item) => [item.type, item.code, item.value]), [[1, 0x130, 1], [0, 0, 0]]);
  assert.equal(rest.length, 10);
  assert.deepEqual(decode(Buffer.concat([rest, two.subarray(10)])).events.map((item) => item.code), [0x130, 0]);
});

test('gamepads: buttons, the hat, the stick and the triggers are the same actions as in the browser', () => {
  const pad = new Pad({ vendor: '28de' });
  assert.deepEqual(feed(pad, event(1, 0x130, 1)), ['ok']);
  assert.deepEqual(feed(pad, event(1, 0x130, 0), event(1, 0x133, 1), event(1, 0x13b, 1)), ['alt', 'play']);
  assert.deepEqual(feed(pad, event(1, 0x133, 0), event(1, 0x13b, 0)), []);
  assert.deepEqual(feed(pad, event(3, 0x10, -1)), ['left'], 'the d-pad as a hat');
  assert.deepEqual(feed(pad, event(3, 0x10, 0), event(3, 0x11, 1)), ['down']);
  assert.deepEqual(feed(pad, event(3, 0x11, 0), event(1, 0x220, 1)), ['up'], 'the d-pad as buttons');
  assert.deepEqual(feed(pad, event(1, 0x220, 0), event(3, 0x00, 30000), event(3, 0x01, 2000)), ['right'], 'the left stick, pushed far');
  assert.deepEqual(feed(pad, event(3, 0x00, 12000)), [], 'and not when only leaning');
  assert.deepEqual(feed(pad, event(3, 0x00, 0), event(3, 0x01, -32768)), ['up']);
  assert.deepEqual(feed(pad, event(3, 0x01, 0), event(3, 0x02, 200)), ['rewind'], 'a trigger of 0 to 255');
  assert.deepEqual(feed(pad, event(3, 0x02, 0), event(3, 0x05, 900)), ['forward'], 'one of 0 to 1023');
  assert.deepEqual(feed(pad, event(3, 0x05, 300)), [], 'let go to less than half');
  assert.deepEqual(feed(pad, event(1, 0x136, 1), event(1, 0x137, 1)), ['next', 'previous']);
  assert.deepEqual(feed(pad, event(0, 3, 0)), [], 'events dropped by the kernel: nothing is held');
});

test('gamepads: a Sony controller has its own stick range and face buttons by place', () => {
  const pad = new Pad({ vendor: '054c' });
  assert.deepEqual(feed(pad, event(3, 0x00, 128), event(3, 0x01, 128)), [], 'centred at 128');
  assert.deepEqual(feed(pad, event(3, 0x00, 250)), ['right']);
  assert.deepEqual(feed(pad, event(3, 0x00, 128), event(1, 0x134, 1)), ['alt'], 'square, on the left, is X');
});

// As Game Mode showed it with a DualSense: the controller itself, which Steam asks
// games to skip, and Steam's pad for it, which is the one read.
const DUALSENSE = { id: '/devices/pci0000:00/usb1/1-4/0003:054C:0CE6.0007/input/input12', name: 'Sony Interactive Entertainment DualSense Wireless Controller', vendor: '054c', product: '0ce6', status: 'skipped', lastInput: null };
const STEAM_PAD = { id: '/devices/virtual/input/input31', name: 'Microsoft X-Box 360 pad 0', vendor: '28de', product: '11ff', status: 'reading', lastInput: null };
const STEAM_FILE = 'ignored=before a slot\n[slot 0]\nname=DualSense Wireless Controller\nVID=0x054c\nPID=0x0ce6\ntype=PS5\nhandle=0x1234\n\n[slot 1]\r\nname=Steam Deck\r\nVID=0x28de\r\nPID=0x1205\r\ntype=steamdeck\r\n';

test('gamepads: Steam\'s file says which controller is behind each of its pads, read the way SDL reads it', () => {
  const pads = parseVirtualPads(STEAM_FILE);
  assert.deepEqual([...pads.keys()], [0, 1]);
  assert.deepEqual(pads.get(0), { name: 'DualSense Wireless Controller', vendor: '054c', product: '0ce6', type: 'ps5' });
  assert.deepEqual(pads.get(1), { name: 'Steam Deck', vendor: '28de', product: '1205', type: 'steamdeck' });
  assert.equal(parseVirtualPads(undefined).size, 0);
  assert.equal(parseVirtualPads('VID=0x054c').size, 0);
});

test('gamepads: a DualSense played through Steam shows as itself, with PlayStation buttons', () => {
  const listed = describe([DUALSENSE, STEAM_PAD], parseVirtualPads(STEAM_FILE));
  const [physical, pad] = listed;
  assert.equal(physical.name, 'DualSense Wireless Controller');
  assert.equal(physical.through, 1);
  assert.deepEqual([pad.steam, pad.player, pad.behind.name, pad.family], [true, 1, 'DualSense Wireless Controller', 'playstation']);
  assert.equal(buttonFamily(listed), 'playstation');
  // Without Steam's file it is still told by what Steam plays.
  const guessed = describe([DUALSENSE, STEAM_PAD]);
  assert.deepEqual([guessed[1].family, guessed[0].through, buttonFamily(guessed)], ['playstation', undefined, 'playstation']);
});

test('gamepads: the buttons shown are those of the controller used last', () => {
  const xbox = { id: '/devices/usb/input/input40', name: 'Microsoft X-Box One S pad', vendor: '045e', product: '02ea', status: 'reading', lastInput: null };
  const sony = { ...STEAM_PAD, lastInput: 1000 };
  assert.equal(buttonFamily(describe([DUALSENSE, sony, xbox], parseVirtualPads(STEAM_FILE))), 'playstation');
  assert.equal(buttonFamily(describe([DUALSENSE, sony, { ...xbox, lastInput: 2000 }], parseVirtualPads(STEAM_FILE))), 'xbox');
  // Two families and nothing pressed yet: the usual letters.
  assert.equal(buttonFamily(describe([DUALSENSE, STEAM_PAD, xbox], parseVirtualPads(STEAM_FILE))), 'xbox');
  // A DualSense read straight from Linux (no Steam), and the Deck behind slot 1.
  assert.equal(buttonFamily(describe([{ ...DUALSENSE, status: 'reading' }])), 'playstation');
  const deck = describe([{ ...STEAM_PAD, name: 'Microsoft X-Box 360 pad 1' }], parseVirtualPads(STEAM_FILE))[0];
  assert.deepEqual([deck.behind.name, deck.family], ['Steam Deck', 'xbox']);
  assert.equal(buttonFamily([]), 'xbox');
});

test('gamepads: names lose the maker in front', () => {
  assert.equal(shortName('Sony Computer Entertainment Wireless Controller'), 'Wireless Controller');
  assert.equal(shortName('Microsoft X-Box One S pad'), 'Microsoft X-Box One S pad');
  assert.equal(shortName(''), '');
});
