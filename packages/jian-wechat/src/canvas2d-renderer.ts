import {
  CornerRadii,
  RgbaColor,
  StrokeStyle,
  WeChatCanvas2DContext,
  WeChatCanvasImage,
  WeChatCanvasNode,
  WeChatDrawCmd,
  WeChatFramePayload,
} from "./protocol";

export interface ImageCache {
  get(cacheKey: string, src: string, onLoad: () => void): WeChatCanvasImage | null;
}

export function createCanvasImageCache(canvas?: WeChatCanvasNode | null): ImageCache {
  const entries = new Map<string, { img: WeChatCanvasImage; ready: boolean; failed: boolean }>();
  return {
    get(cacheKey: string, src: string, onLoad: () => void): WeChatCanvasImage | null {
      const existing = entries.get(cacheKey);
      if (existing) {
        return existing.ready && !existing.failed ? existing.img : null;
      }
      if (!canvas || typeof canvas.createImage !== "function" || !src) {
        return null;
      }
      const img = canvas.createImage();
      const rec = { img, ready: false, failed: false };
      entries.set(cacheKey, rec);
      img.onload = () => {
        rec.ready = true;
        onLoad();
      };
      img.onerror = () => {
        rec.failed = true;
      };
      img.src = src;
      return null;
    },
  };
}

function rgbaCss(c: RgbaColor, extraAlpha = 1): string {
  const alpha = Math.max(0, Math.min(1, (c.a / 255) * extraAlpha));
  return `rgba(${c.r}, ${c.g}, ${c.b}, ${alpha.toFixed(4)})`;
}

function clearColorCss(packed: number): string {
  const r = (packed >>> 24) & 0xff;
  const g = (packed >>> 16) & 0xff;
  const b = (packed >>> 8) & 0xff;
  const a = (packed & 0xff) / 255;
  return `rgba(${r}, ${g}, ${b}, ${a.toFixed(4)})`;
}

function traceRoundedRect(
  ctx: WeChatCanvas2DContext,
  x: number,
  y: number,
  w: number,
  h: number,
  radii: CornerRadii
): void {
  const maxR = Math.max(0, Math.min(w, h) * 0.5);
  const tl = Math.min(Math.max(0, radii.tl), maxR);
  const tr = Math.min(Math.max(0, radii.tr), maxR);
  const br = Math.min(Math.max(0, radii.br), maxR);
  const bl = Math.min(Math.max(0, radii.bl), maxR);

  ctx.beginPath();
  ctx.moveTo(x + tl, y);
  ctx.lineTo(x + w - tr, y);
  if (tr > 0) {
    ctx.arcTo(x + w, y, x + w, y + tr, tr);
  }
  ctx.lineTo(x + w, y + h - br);
  if (br > 0) {
    ctx.arcTo(x + w, y + h, x + w - br, y + h, br);
  }
  ctx.lineTo(x + bl, y + h);
  if (bl > 0) {
    ctx.arcTo(x, y + h, x, y + h - bl, bl);
  }
  ctx.lineTo(x, y + tl);
  if (tl > 0) {
    ctx.arcTo(x, y, x + tl, y, tl);
  }
  ctx.closePath();
}

function applyStroke(
  ctx: WeChatCanvas2DContext,
  stroke: StrokeStyle | null | undefined,
  opacity: number
): void {
  if (!stroke || stroke.width <= 0) {
    return;
  }
  ctx.lineWidth = stroke.width;
  ctx.strokeStyle = rgbaCss(stroke.color, opacity);
  ctx.stroke();
}

function formatCssFont(family: string, size: number, weight: number, italic: boolean): string {
  const style = italic ? "italic " : "";
  const w = Math.max(100, Math.min(900, Math.round(weight || 400)));
  const px = Math.max(1, size || 14);
  const fam = family && family.trim().length > 0 ? family : "sans-serif";
  return `${style}${w} ${px}px ${fam}`;
}

function drawIconFallback(
  ctx: WeChatCanvas2DContext,
  cmd: Extract<WeChatDrawCmd, { op: "icon" }>
): void {
  const cx = cmd.x + cmd.w * 0.5;
  const cy = cmd.y + cmd.h * 0.5;
  const r = Math.max(2, Math.min(cmd.w, cmd.h) * 0.42);
  ctx.save();
  ctx.fillStyle = rgbaCss(cmd.color);
  ctx.strokeStyle = rgbaCss(cmd.color);
  ctx.lineWidth = Math.max(1.5, Math.min(cmd.w, cmd.h) * 0.1);
  if (cmd.name.indexOf("star") >= 0) {
    ctx.beginPath();
    for (let i = 0; i < 10; i += 1) {
      const ang = -Math.PI * 0.5 + (i * Math.PI) / 5;
      const rad = i % 2 === 0 ? r : r * 0.45;
      const px = cx + Math.cos(ang) * rad;
      const py = cy + Math.sin(ang) * rad;
      if (i === 0) ctx.moveTo(px, py);
      else ctx.lineTo(px, py);
    }
    ctx.closePath();
    ctx.fill();
  } else if (cmd.name.indexOf("check") >= 0) {
    ctx.beginPath();
    ctx.moveTo(cx - r * 0.65, cy);
    ctx.lineTo(cx - r * 0.15, cy + r * 0.5);
    ctx.lineTo(cx + r * 0.7, cy - r * 0.45);
    ctx.stroke();
  } else {
    ctx.beginPath();
    ctx.arc(cx, cy, r, 0, Math.PI * 2);
    ctx.stroke();
  }
  ctx.restore();
}

export function renderFrameToCanvas2D(
  ctx: WeChatCanvas2DContext,
  payload: WeChatFramePayload,
  imageCache: ImageCache,
  requestRedraw: () => void
): void {
  const { width, height, dpr } = payload.viewport;
  ctx.save();
  ctx.scale(dpr, dpr);
  ctx.clearRect(0, 0, width, height);
  ctx.fillStyle = clearColorCss(payload.clearColor);
  ctx.fillRect(0, 0, width, height);

  const stackDepth: number[] = [];

  for (let i = 0; i < payload.commands.length; i += 1) {
    const cmd = payload.commands[i];
    switch (cmd.op) {
      case "pushClip":
        ctx.save();
        stackDepth.push(1);
        ctx.beginPath();
        ctx.rect(cmd.x, cmd.y, cmd.w, cmd.h);
        ctx.clip();
        break;
      case "pushTransform":
        ctx.save();
        stackDepth.push(1);
        if (typeof ctx.transform === "function") {
          ctx.transform(cmd.m[0], cmd.m[1], cmd.m[2], cmd.m[3], cmd.m[4], cmd.m[5]);
        } else {
          ctx.translate(cmd.m[4], cmd.m[5]);
        }
        break;
      case "pop":
        if (stackDepth.length > 0) {
          stackDepth.pop();
          ctx.restore();
        }
        break;
      case "pushLayer":
        ctx.save();
        stackDepth.push(1);
        break;
      case "pushOpacity":
        ctx.save();
        stackDepth.push(1);
        ctx.globalAlpha = ctx.globalAlpha * Math.max(0, Math.min(1, cmd.alpha));
        break;
      case "popLayer":
        if (stackDepth.length > 0) {
          stackDepth.pop();
          ctx.restore();
        }
        break;
      case "applyBlur":
        // Canvas 2D lacks portable offscreen filter across Mini Program runtimes; no-op cleanly.
        break;
      case "applyShadow":
        ctx.shadowColor = rgbaCss(cmd.color);
        ctx.shadowOffsetX = cmd.dx;
        ctx.shadowOffsetY = cmd.dy;
        ctx.shadowBlur = Math.max(0, cmd.blur);
        break;
      case "rect":
        ctx.beginPath();
        ctx.rect(cmd.x, cmd.y, cmd.w, cmd.h);
        if (cmd.fill) {
          ctx.fillStyle = rgbaCss(cmd.fill, cmd.opacity);
          ctx.fill();
        }
        applyStroke(ctx, cmd.stroke, cmd.opacity);
        break;
      case "roundedRect":
        traceRoundedRect(ctx, cmd.x, cmd.y, cmd.w, cmd.h, cmd.radii);
        if (cmd.fill) {
          ctx.fillStyle = rgbaCss(cmd.fill, cmd.opacity);
          ctx.fill();
        }
        applyStroke(ctx, cmd.stroke, cmd.opacity);
        break;
      case "path":
        ctx.beginPath();
        for (let s = 0; s < cmd.steps.length; s += 1) {
          const step = cmd.steps[s];
          if (step.k === "m") ctx.moveTo(step.x, step.y);
          else if (step.k === "l") ctx.lineTo(step.x, step.y);
          else if (step.k === "q") ctx.quadraticCurveTo(step.cx, step.cy, step.x, step.y);
          else if (step.k === "c")
            ctx.bezierCurveTo(step.c1x, step.c1y, step.c2x, step.c2y, step.x, step.y);
          else ctx.closePath();
        }
        if (cmd.fill) {
          ctx.fillStyle = rgbaCss(cmd.fill, cmd.opacity);
          ctx.fill();
        }
        applyStroke(ctx, cmd.stroke, cmd.opacity);
        break;
      case "image": {
        const img = imageCache.get(cmd.cacheKey, cmd.src, requestRedraw);
        if (img && typeof ctx.drawImage === "function") {
          ctx.save();
          ctx.globalAlpha = ctx.globalAlpha * Math.max(0, Math.min(1, cmd.opacity));
          ctx.drawImage(img, cmd.x, cmd.y, cmd.w, cmd.h);
          ctx.restore();
        }
        break;
      }
      case "text":
        ctx.save();
        ctx.font = formatCssFont(cmd.fontFamily, cmd.fontSize, cmd.fontWeight, false);
        ctx.fillStyle = rgbaCss(cmd.color);
        ctx.textAlign = cmd.align === "center" ? "center" : cmd.align === "end" ? "right" : "left";
        ctx.textBaseline = "top";
        ctx.fillText(cmd.content, cmd.x, cmd.y, cmd.maxWidth > 0 ? cmd.maxWidth : undefined);
        ctx.restore();
        break;
      case "richText": {
        ctx.save();
        ctx.textBaseline = "top";
        ctx.textAlign = "left";
        let cursorX = cmd.x;
        for (let s = 0; s < cmd.spans.length; s += 1) {
          const sp = cmd.spans[s];
          ctx.font = formatCssFont(sp.fontFamily, sp.fontSize, sp.fontWeight, sp.italic);
          ctx.fillStyle = rgbaCss(sp.color);
          ctx.fillText(sp.content, cursorX, cmd.y);
          cursorX += ctx.measureText(sp.content).width;
        }
        ctx.restore();
        break;
      }
      case "linearGradientRect": {
        const rad = ((cmd.angleDeg - 90) * Math.PI) / 180;
        const cx = cmd.x + cmd.w * 0.5;
        const cy = cmd.y + cmd.h * 0.5;
        const dx = Math.cos(rad) * cmd.w * 0.5;
        const dy = Math.sin(rad) * cmd.h * 0.5;
        const grad = ctx.createLinearGradient(cx - dx, cy - dy, cx + dx, cy + dy);
        for (let s = 0; s < cmd.stops.length; s += 1) {
          grad.addColorStop(cmd.stops[s].offset, rgbaCss(cmd.stops[s].color, cmd.opacity));
        }
        traceRoundedRect(ctx, cmd.x, cmd.y, cmd.w, cmd.h, cmd.radii);
        ctx.fillStyle = grad;
        ctx.fill();
        applyStroke(ctx, cmd.stroke, cmd.opacity);
        break;
      }
      case "radialGradientRect": {
        const cx = cmd.x + cmd.cx * cmd.w;
        const cy = cmd.y + cmd.cy * cmd.h;
        const r = Math.max(1, cmd.radius * Math.max(cmd.w, cmd.h));
        const grad = ctx.createRadialGradient(cx, cy, 0, cx, cy, r);
        for (let s = 0; s < cmd.stops.length; s += 1) {
          grad.addColorStop(cmd.stops[s].offset, rgbaCss(cmd.stops[s].color, cmd.opacity));
        }
        traceRoundedRect(ctx, cmd.x, cmd.y, cmd.w, cmd.h, cmd.radii);
        ctx.fillStyle = grad;
        ctx.fill();
        applyStroke(ctx, cmd.stroke, cmd.opacity);
        break;
      }
      case "meshGradientRect": {
        const fallback = cmd.colors[0] || { r: 37, g: 99, b: 235, a: 255 };
        traceRoundedRect(ctx, cmd.x, cmd.y, cmd.w, cmd.h, cmd.radii);
        ctx.fillStyle = rgbaCss(fallback, cmd.opacity);
        ctx.fill();
        applyStroke(ctx, cmd.stroke, cmd.opacity);
        break;
      }
      case "shaderRect":
        traceRoundedRect(ctx, cmd.x, cmd.y, cmd.w, cmd.h, cmd.radii);
        ctx.fillStyle = rgbaCss(cmd.fallback, cmd.opacity);
        ctx.fill();
        applyStroke(ctx, cmd.stroke, cmd.opacity);
        break;
      case "shadowedRect":
        ctx.save();
        ctx.shadowColor = rgbaCss(cmd.color);
        ctx.shadowOffsetX = cmd.dx;
        ctx.shadowOffsetY = cmd.dy;
        ctx.shadowBlur = Math.max(0, cmd.blur);
        traceRoundedRect(ctx, cmd.x, cmd.y, cmd.w, cmd.h, cmd.radii);
        ctx.fillStyle = rgbaCss({ r: 255, g: 255, b: 255, a: 1 });
        ctx.fill();
        ctx.restore();
        break;
      case "icon":
        drawIconFallback(ctx, cmd);
        break;
    }
  }

  while (stackDepth.length > 0) {
    stackDepth.pop();
    ctx.restore();
  }
  ctx.restore();
}
