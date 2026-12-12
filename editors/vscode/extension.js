const vscode = require("vscode");
const { spawn } = require("child_process");

let clientProcess = null;
let nextRequestId = 1;
const pendingRequests = new Map();
let diagnosticCollection = null;
let buffer = Buffer.alloc(0);

function sendMessage(msg) {
  if (!clientProcess || !clientProcess.stdin.writable) return;
  const json = JSON.stringify(msg);
  const body = Buffer.from(json, "utf8");
  const header = Buffer.from(`Content-Length: ${body.length}\r\n\r\n`, "ascii");
  clientProcess.stdin.write(Buffer.concat([header, body]));
}

function sendRequest(method, params) {
  const id = nextRequestId++;
  return new Promise((resolve, reject) => {
    pendingRequests.set(id, { resolve, reject });
    sendMessage({ jsonrpc: "2.0", id, method, params });
    setTimeout(() => {
      if (pendingRequests.has(id)) {
        pendingRequests.delete(id);
        resolve(null);
      }
    }, 3000);
  });
}

function sendNotification(method, params) {
  sendMessage({ jsonrpc: "2.0", method, params });
}

function handleIncomingData(chunk) {
  buffer = Buffer.concat([buffer, chunk]);
  while (true) {
    const sepIndex = buffer.indexOf("\r\n\r\n");
    if (sepIndex === -1) break;
    const headerStr = buffer.slice(0, sepIndex).toString("ascii");
    const match = /Content-Length:\s*(\d+)/i.exec(headerStr);
    if (!match) {
      buffer = buffer.slice(sepIndex + 4);
      continue;
    }
    const len = parseInt(match[1], 10);
    const totalLen = sepIndex + 4 + len;
    if (buffer.length < totalLen) break;

    const bodyStr = buffer.slice(sepIndex + 4, totalLen).toString("utf8");
    buffer = buffer.slice(totalLen);

    try {
      const msg = JSON.parse(bodyStr);
      if (msg.id !== undefined && pendingRequests.has(msg.id)) {
        const { resolve } = pendingRequests.get(msg.id);
        pendingRequests.delete(msg.id);
        resolve(msg.result);
      } else if (msg.method === "textDocument/publishDiagnostics" && msg.params) {
        applyDiagnostics(msg.params);
      }
    } catch (_) {
      // Ignore malformed JSON frames
    }
  }
}

function toVscodeRange(r) {
  return new vscode.Range(
    new vscode.Position(r.start.line, r.start.character),
    new vscode.Position(r.end.line, r.end.character)
  );
}

function applyDiagnostics(params) {
  if (!diagnosticCollection) return;
  const uri = vscode.Uri.parse(params.uri);
  const diags = (params.diagnostics || []).map((d) => {
    const sev =
      d.severity === 2
        ? vscode.DiagnosticSeverity.Warning
        : vscode.DiagnosticSeverity.Error;
    const diag = new vscode.Diagnostic(toVscodeRange(d.range), d.message, sev);
    diag.source = "swan";
    if (d.code) diag.code = d.code;
    return diag;
  });
  diagnosticCollection.set(uri, diags);
}

async function activate(context) {
  diagnosticCollection = vscode.languages.createDiagnosticCollection("swan");
  context.subscriptions.push(diagnosticCollection);

  const config = vscode.workspace.getConfiguration("swan");
  const exePath = config.get("executablePath") || "swan";

  clientProcess = spawn(exePath, ["lsp"], { stdio: ["pipe", "pipe", "pipe"] });
  clientProcess.stdout.on("data", handleIncomingData);
  clientProcess.on("error", (err) => {
    vscode.window.showWarningMessage(
      `Swan LSP failed to start (${exePath} lsp): ${err.message}`
    );
  });

  await sendRequest("initialize", {
    processId: process.pid,
    rootUri: vscode.workspace.workspaceFolders?.[0]?.uri.toString() || null,
    capabilities: {},
  });
  sendNotification("initialized", {});

  for (const doc of vscode.workspace.textDocuments) {
    if (doc.languageId === "swan") {
      sendNotification("textDocument/didOpen", {
        textDocument: {
          uri: doc.uri.toString(),
          languageId: "swan",
          version: doc.version,
          text: doc.getText(),
        },
      });
    }
  }

  context.subscriptions.push(
    vscode.workspace.onDidOpenTextDocument((doc) => {
      if (doc.languageId !== "swan") return;
      sendNotification("textDocument/didOpen", {
        textDocument: {
          uri: doc.uri.toString(),
          languageId: "swan",
          version: doc.version,
          text: doc.getText(),
        },
      });
    }),
    vscode.workspace.onDidChangeTextDocument((e) => {
      if (e.document.languageId !== "swan") return;
      sendNotification("textDocument/didChange", {
        textDocument: {
          uri: e.document.uri.toString(),
          version: e.document.version,
        },
        contentChanges: [{ text: e.document.getText() }],
      });
    }),
    vscode.workspace.onDidCloseTextDocument((doc) => {
      if (doc.languageId !== "swan") return;
      sendNotification("textDocument/didClose", {
        textDocument: { uri: doc.uri.toString() },
      });
    }),
    vscode.languages.registerHoverProvider("swan", {
      async provideHover(doc, pos) {
        const res = await sendRequest("textDocument/hover", {
          textDocument: { uri: doc.uri.toString() },
          position: { line: pos.line, character: pos.character },
        });
        if (!res || !res.contents) return null;
        return new vscode.Hover(new vscode.MarkdownString(res.contents.value));
      },
    }),
    vscode.languages.registerDefinitionProvider("swan", {
      async provideDefinition(doc, pos) {
        const res = await sendRequest("textDocument/definition", {
          textDocument: { uri: doc.uri.toString() },
          position: { line: pos.line, character: pos.character },
        });
        if (!res || !res.uri) return null;
        return new vscode.Location(vscode.Uri.parse(res.uri), toVscodeRange(res.range));
      },
    }),
    vscode.languages.registerDocumentSymbolProvider("swan", {
      async provideDocumentSymbols(doc) {
        const res = await sendRequest("textDocument/documentSymbol", {
          textDocument: { uri: doc.uri.toString() },
        });
        if (!Array.isArray(res)) return [];
        const mapSym = (s) => {
          const sym = new vscode.DocumentSymbol(
            s.name,
            "",
            s.kind === 23
              ? vscode.SymbolKind.Struct
              : s.kind === 10
              ? vscode.SymbolKind.Enum
              : s.kind === 6
              ? vscode.SymbolKind.Method
              : vscode.SymbolKind.Function,
            toVscodeRange(s.range),
            toVscodeRange(s.selectionRange)
          );
          if (Array.isArray(s.children)) {
            sym.children = s.children.map(mapSym);
          }
          return sym;
        };
        return res.map(mapSym);
      },
    }),
    vscode.languages.registerCompletionItemProvider(
      "swan",
      {
        async provideCompletionItems(doc, pos) {
          const res = await sendRequest("textDocument/completion", {
            textDocument: { uri: doc.uri.toString() },
            position: { line: pos.line, character: pos.character },
          });
          if (!Array.isArray(res)) return [];
          return res.map((item) => new vscode.CompletionItem(item.label));
        },
      },
      "."
    )
  );
}

function deactivate() {
  if (clientProcess) {
    sendNotification("exit", {});
    clientProcess.kill();
    clientProcess = null;
  }
}

module.exports = { activate, deactivate };
