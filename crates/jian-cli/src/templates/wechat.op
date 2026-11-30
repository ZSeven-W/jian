{
  "formatVersion": "1.0",
  "version": "1.0.0",
  "id": "{{APP_ID}}",
  "app": {
    "name": "{{APP_NAME}}",
    "version": "0.1.0",
    "id": "{{APP_ID}}",
    "capabilities": ["storage", "network", "clipboard", "notifications"]
  },
  "state": {
    "count": { "type": "int", "default": 0 },
    "note": { "type": "string", "default": "" }
  },
  "children": [
    {
      "type": "frame",
      "id": "root",
      "x": 0,
      "y": 0,
      "width": 375,
      "height": 667,
      "fill": [{ "type": "solid", "color": "#f8fafc" }],
      "children": [
        {
          "type": "rectangle",
          "id": "header-card",
          "x": 16,
          "y": 20,
          "width": 343,
          "height": 96,
          "cornerRadius": 16,
          "fill": [
            {
              "type": "linear_gradient",
              "angle": 120,
              "stops": [
                { "offset": 0, "color": "#07c160" },
                { "offset": 1, "color": "#2563eb" }
              ]
            }
          ],
          "children": [
            {
              "type": "text",
              "id": "app-title",
              "x": 20,
              "y": 24,
              "width": 300,
              "height": 32,
              "content": "{{APP_NAME}}",
              "fontSize": 22,
              "fontWeight": 700,
              "fill": [{ "type": "solid", "color": "#ffffff" }]
            },
            {
              "type": "text",
              "id": "subtitle",
              "x": 20,
              "y": 58,
              "width": 300,
              "height": 20,
              "content": "WXWebAssembly + Canvas 2D",
              "fontSize": 13,
              "fontWeight": 500,
              "fill": [{ "type": "solid", "color": "#e2e8f0" }]
            }
          ]
        },
        {
          "type": "text",
          "id": "counter-label",
          "x": 20,
          "y": 144,
          "width": 335,
          "height": 36,
          "content": "Count: 0",
          "fontSize": 24,
          "fontWeight": 700,
          "fill": [{ "type": "solid", "color": "#0f172a" }],
          "bindings": { "content": "`Count: ${$app.count}`" }
        },
        {
          "type": "rectangle",
          "id": "tap-btn",
          "x": 20,
          "y": 196,
          "width": 335,
          "height": 48,
          "cornerRadius": 12,
          "fill": [{ "type": "solid", "color": "#07c160" }],
          "events": {
            "onTap": [
              { "set": { "$app.count": "$app.count + 1" } },
              { "storage_set": { "last_count": "$app.count" } },
              { "toast": { "message": "'Saved!'", "level": "success" } }
            ]
          },
          "children": [
            {
              "type": "text",
              "id": "tap-btn-label",
              "x": 0,
              "y": 13,
              "width": 335,
              "height": 22,
              "content": "Tap +1",
              "fontSize": 16,
              "fontWeight": 600,
              "textAlign": "center",
              "fill": [{ "type": "solid", "color": "#ffffff" }]
            }
          ]
        },
        {
          "type": "text_input",
          "id": "note-input",
          "x": 20,
          "y": 268,
          "width": 335,
          "height": 44,
          "placeholder": "Enter note...",
          "fontSize": 16,
          "bindings": { "bind:value": "$app.note" }
        }
      ]
    }
  ]
}
