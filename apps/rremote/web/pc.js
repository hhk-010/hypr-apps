// This PC: what it is at, and the switches. Loaded before app.js, whose
// helpers it uses once something is drawn. A switch is asked for by its name
// and a value; what that runs is decided on the PC (switches.rs).

const gigabytes = (bytes) => `${(bytes / 2 ** 30).toFixed(1)} GB`;
const percent = (fraction) => `${Math.round(fraction * 100)}%`;

// As disks are sold.
function space(bytes) {
  const size = bytes / 1e9;
  return size >= 1000 ? `${(size / 1000).toFixed(1)} TB` : `${size.toFixed(size < 10 ? 1 : 0)} GB`;
}

function speed(bytes) {
  return bytes < 1e6 ? `${Math.round(bytes / 1e3)} kB/s` : `${(bytes / 1e6).toFixed(1)} MB/s`;
}

function lasted(seconds) {
  const [days, hours, minutes] = [Math.floor(seconds / 86400), Math.floor(seconds / 3600) % 24, Math.floor(seconds / 60) % 60];
  return days ? `${days} d ${hours} h` : hours ? `${hours} h ${minutes} min` : `${minutes} min`;
}

// Full is trouble for a disk, and for memory; a processor may well be busy.
function meter(name, fraction, says, fills = true) {
  const level = !fills || fraction < 0.8 ? "" : fraction < 0.9 ? "high" : "full";
  return make("div", level, make("p", "muted", name), make("strong", "", percent(fraction)), bar(fraction), says ? make("p", "muted", says) : null);
}

function drawPc({ processor, memory, graphics, disks, temperatures, down, up, uptime, switches }) {
  const of = ({ used, total }) => `${gigabytes(used)} of ${gigabytes(total)}`;
  const facts = [
    ...temperatures.map(({ name, degrees }) => [name, `${Math.round(degrees)} °C`]),
    ["Download", speed(down)],
    ["Upload", speed(up)],
    ["Running for", lasted(uptime)],
  ];
  return [
    make("div", "switches", ...drawSwitches(switches)),
    make("h2", "", "In use"),
    make("div", "meters tiles",
      meter("Processor", processor.used, processor.name, false),
      meter("Memory", memory.total ? memory.used / memory.total : 0, of(memory)),
      graphics ? meter("Graphics card", graphics.used, graphics.name, false) : null,
      graphics?.memory.total ? meter("Graphics memory", graphics.memory.used / graphics.memory.total, of(graphics.memory)) : null,
      ...disks.map(({ path, used, free, size }) => meter(`Disk ${path}`, used, `${space(free)} free of ${space(size)}`))),
    make("h2", "", "Temperatures and network"),
    make("dl", "facts panel padded", ...facts.flatMap(([name, says]) => [make("dt", "", name), make("dd", "", says)])),
  ];
}

async function turnSwitch(name, to, control) {
  control.disabled = true;
  refused = null;
  try {
    await tell("/api/pc/switch", { switch: name, to });
  } catch (error) {
    refused = `That was not switched: ${error.message}`;
  }
  holding = false;
  ask();
}

// One that this PC does not have, or that does not say what it is at, is left out.
function drawSwitches({ caffeine, do_not_disturb: quiet, night_light: night, mute, volume, power }) {
  return [
    onOff("Keep awake", "awake", "caffeine", caffeine),
    onOff("Do not disturb", "quiet", "do_not_disturb", quiet),
    onOff("Mute", "mute", "mute", mute),
    night && nightLight(night),
    volume === null ? null : volumeSlider(volume),
    night && warmthSlider(night.temperature),
    power === null ? null : powerChoice(power),
  ].filter(Boolean);
}

// The whole tile is the switch, and lit while it is on.
function onOff(name, drawing, key, on, says = on ? "On" : "Off") {
  if (on === null) return null;
  const button = make("button", "switch", icon(drawing), make("strong", "", name), make("span", "", says));
  button.type = "button";
  button.setAttribute("role", "switch");
  button.setAttribute("aria-checked", on);
  button.setAttribute("aria-label", name);
  button.addEventListener("click", () => turnSwitch(key, on ? "off" : "on", button));
  return button;
}

// On is on its schedule, so by day it says when it starts.
function nightLight({ enabled, force, active, from }) {
  const on = enabled || (force && active);
  const starts = from ? new Date(`2000-01-01T${from}`).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }) : "sunset";
  const says = !on ? "Off" : force ? "On all day" : active ? "On" : `From ${starts}`;
  return onOff("Night light", "night", "night_light", on, says);
}

function volumeSlider(volume) {
  return slide("Volume", "volume", "volume", { max: 100, step: 5, value: volume }, (at) => at, (at) => `${at}%`);
}

// Further right is warmer, which is fewer kelvin. The ends are those of
// `Kelvin` in switches.rs.
function warmthSlider(kelvin) {
  const [coolest, warmest] = [6000, 2500];
  const range = { max: coolest - warmest, step: 100, value: coolest - kelvin };
  return slide("Warmth", "night", "warmth", range, (at) => coolest - at, (at) => `${coolest - at} K`);
}

// `sent` and `said` make what the PC is asked for and what is shown of where the slider is.
function slide(name, drawing, key, { max, step, value }, sent, said) {
  const slider = make("input");
  const says = make("span");
  Object.assign(slider, { type: "range", min: 0, max, step, value });
  slider.setAttribute("aria-label", name);
  const fill = () => {
    slider.style.setProperty("--at", `${(slider.value / max) * 100}%`);
    slider.setAttribute("aria-valuetext", said(slider.value));
    says.textContent = said(slider.value);
  };
  fill();
  slider.addEventListener("input", () => {
    holding = true;
    fill();
  });
  // Let go where it was: nothing has changed, so nothing else says it is over.
  for (const end of ["pointerup", "pointercancel", "blur"]) slider.addEventListener(end, () => (holding = false));
  slider.addEventListener("change", () => turnSwitch(key, sent(Number(slider.value)), slider));
  return make("div", "slider", slider, icon(drawing), make("strong", "", name), says);
}

function powerChoice(power) {
  const names = { "power-saver": "Saver", balanced: "Balanced", performance: "Performance" };
  const choice = pick("Power", Object.entries(names), power);
  choice.addEventListener("change", () => turnSwitch("power", choice.value, choice));
  return choice;
}
