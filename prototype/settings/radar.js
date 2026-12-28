"use strict";
const RADAR_AXES = [
  { key: "speech", label: "话量", angle: -90 },
  { key: "initiative", label: "主动", angle: -30 },
  { key: "expression", label: "表现力", angle: 30 },
  { key: "empathy", label: "共情", angle: 90 },
  { key: "humor", label: "幽默", angle: 150 },
  { key: "emoji", label: "Emoji", angle: 210 },
];

const PERSONA_PRESETS = {
  balanced: { speech: 65, initiative: 60, expression: 62, empathy: 70, humor: 52, emoji: 35 },
  lively: { speech: 86, initiative: 82, expression: 84, empathy: 68, humor: 74, emoji: 80 },
  calm: { speech: 38, initiative: 35, expression: 42, empathy: 86, humor: 30, emoji: 18 },
  witty: { speech: 62, initiative: 58, expression: 80, empathy: 56, humor: 88, emoji: 32 },
};

function buildRadarSvg(metrics, accent) {
  const cx = 74;
  const cy = 58;
  const rMax = 36;
  const pt = (angleDeg, ratio) => {
    const rad = (angleDeg * Math.PI) / 180;
    return [cx + Math.cos(rad) * rMax * ratio, cy + Math.sin(rad) * rMax * ratio];
  };
  const ring = (ratio) =>
    RADAR_AXES.map((a) => pt(a.angle, ratio).map((n) => n.toFixed(1)).join(",")).join(" ");
  const dataPts = RADAR_AXES.map((a) =>
    pt(a.angle, Math.max(0.12, (metrics[a.key] || 0) / 100))
      .map((n) => n.toFixed(1))
      .join(",")
  ).join(" ");
  const spokes = RADAR_AXES.map((a) => {
    const [x, y] = pt(a.angle, 1);
    return `<line x1="${cx}" y1="${cy}" x2="${x.toFixed(1)}" y2="${y.toFixed(1)}" stroke="currentColor" stroke-opacity="0.16" />`;
  }).join("");
  const labels = RADAR_AXES.map((a) => {
    const [x, y] = pt(a.angle, 1.32);
    return `<text x="${x.toFixed(1)}" y="${(y + 3).toFixed(1)}" text-anchor="middle" font-size="9" fill="currentColor" fill-opacity="0.65">${a.label}</text>`;
  }).join("");

  return `
    <svg viewBox="0 0 148 116" aria-hidden="true">
      <polygon points="${ring(1)}" fill="none" stroke="currentColor" stroke-opacity="0.22" />
      <polygon points="${ring(0.66)}" fill="none" stroke="currentColor" stroke-opacity="0.12" />
      <polygon points="${ring(0.33)}" fill="none" stroke="currentColor" stroke-opacity="0.12" />
      ${spokes}
      <polygon points="${dataPts}" fill="${accent}" fill-opacity="0.22" stroke="${accent}" stroke-width="1.6" />
      ${labels}
    </svg>
  `;
}
