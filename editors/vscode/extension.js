const vscode = require("vscode");
const path = require("path");
const { spawn } = require("child_process");

function getSwanExecutablePath() {
  const config = vscode.workspace.getConfiguration("swan");
  return config.get("executablePath") || "swan";
}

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

  const exePath = getSwanExecutablePath();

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
    ),
    vscode.commands.registerCommand("swan.runFile", async (resourceUri) => {
      const editor = vscode.window.activeTextEditor;
      let targetUri = resourceUri;
      if (!targetUri && editor && editor.document.languageId === "swan") {
        targetUri = editor.document.uri;
      }
      if (!targetUri) {
        vscode.window.showErrorMessage("Open a .swan file to run it.");
        return;
      }
      const doc = vscode.workspace.textDocuments.find(
        (d) => d.uri.toString() === targetUri.toString()
      );
      if (doc && doc.isDirty) {
        await doc.save();
      }
      const filePath = targetUri.fsPath;
      const folder = vscode.workspace.getWorkspaceFolder(targetUri);
      const cwd = folder ? folder.uri.fsPath : path.dirname(filePath);
      const task = new vscode.Task(
        { type: "swan" },
        folder || vscode.TaskScope.Workspace,
        "Run Swan File",
        "swan",
        new vscode.ProcessExecution(getSwanExecutablePath(), ["run", filePath], { cwd })
      );
      await vscode.tasks.executeTask(task);
    }),
    vscode.debug.registerDebugConfigurationProvider("swan", new SwanDebugConfigurationProvider()),
    vscode.debug.registerDebugAdapterDescriptorFactory("swan", {
      createDebugAdapterDescriptor() {
        return new vscode.DebugAdapterInlineImplementation(new SwanRunDebugSession());
      },
    })
  );
}

class SwanDebugConfigurationProvider {
  provideDebugConfigurations() {
    return [
      {
        type: "swan",
        request: "launch",
        name: "Run Swan File",
        program: "${file}",
      },
    ];
  }

  async resolveDebugConfiguration(_folder, config) {
    if (!config.type && !config.request && !config.name) {
      const editor = vscode.window.activeTextEditor;
      if (editor && editor.document.languageId === "swan") {
        config.type = "swan";
        config.name = "Run Swan File";
        config.request = "launch";
        config.program = "${file}";
      }
    }
    if (!config.program) {
      vscode.window.showErrorMessage("Cannot find a Swan file to run.");
      return undefined;
    }
    const editor = vscode.window.activeTextEditor;
    if (editor && editor.document.isDirty && editor.document.languageId === "swan") {
      await editor.document.save();
    }
    return config;
  }
}

class SwanRunDebugSession {
  constructor() {
    this._onDidSendMessage = new vscode.EventEmitter();
    this.onDidSendMessage = this._onDidSendMessage.event;
    this._seq = 1;
    this._proc = null;
    this._launchArgs = null;
    this._started = false;
  }

  _send(msg) {
    this._onDidSendMessage.fire(msg);
  }

  _sendResponse(request, body = {}, success = true, message) {
    const resp = {
      seq: this._seq++,
      type: "response",
      request_seq: request.seq,
      success,
      command: request.command,
    };
    if (success) {
      resp.body = body;
    } else {
      resp.message = message || "Request failed";
    }
    this._send(resp);
  }

  _sendEvent(event, body = {}) {
    this._send({
      seq: this._seq++,
      type: "event",
      event,
      body,
    });
  }

  _output(category, text) {
    this._sendEvent("output", { category, output: text });
  }

  _startProgram() {
    if (this._started) return;
    this._started = true;

    const args = this._launchArgs || {};
    const program = args.program;
    if (!program) {
      this._output("stderr", "No `program` specified in launch configuration.\n");
      this._sendEvent("exited", { exitCode: 1 });
      this._sendEvent("terminated");
      return;
    }

    const exePath = getSwanExecutablePath();
    const folder = vscode.workspace.getWorkspaceFolder(vscode.Uri.file(program));
    const cwd = args.cwd || (folder ? folder.uri.fsPath : path.dirname(program));
    const proc = spawn(exePath, ["run", program], {
      cwd,
      stdio: ["ignore", "pipe", "pipe"],
    });
    this._proc = proc;

    proc.stdout.on("data", (chunk) => {
      this._output("stdout", chunk.toString("utf8"));
    });
    proc.stderr.on("data", (chunk) => {
      this._output("stderr", chunk.toString("utf8"));
    });
    proc.on("error", (err) => {
      this._output("stderr", `Failed to run \`${exePath} run\`: ${err.message}\n`);
      this._proc = null;
      this._sendEvent("exited", { exitCode: 1 });
      this._sendEvent("terminated");
    });
    proc.on("close", (code) => {
      const exitCode = code === null ? 0 : code;
      this._output("console", `\n[swan run exited with code ${exitCode}]\n`);
      this._proc = null;
      this._sendEvent("exited", { exitCode });
      this._sendEvent("terminated");
    });
  }

  handleMessage(message) {
    if (!message || message.type !== "request") return;

    switch (message.command) {
      case "initialize":
        this._sendResponse(message, {
          supportsConfigurationDoneRequest: true,
          supportsTerminateRequest: true,
        });
        this._sendEvent("initialized");
        break;
      case "launch":
        this._launchArgs = message.arguments || {};
        this._sendResponse(message);
        break;
      case "configurationDone":
        this._sendResponse(message);
        this._startProgram();
        break;
      case "setBreakpoints":
        this._sendResponse(message, { breakpoints: [] });
        break;
      case "setExceptionBreakpoints":
        this._sendResponse(message);
        break;
      case "threads":
        this._sendResponse(message, { threads: [{ id: 1, name: "main" }] });
        break;
      case "terminate":
      case "disconnect":
        if (this._proc) {
          this._proc.kill();
          this._proc = null;
        }
        this._sendResponse(message);
        break;
      default:
        this._sendResponse(message);
        break;
    }
  }

  dispose() {
    if (this._proc) {
      this._proc.kill();
      this._proc = null;
    }
    this._onDidSendMessage.dispose();
  }
}

function deactivate() {
  if (clientProcess) {
    sendNotification("exit", {});
    clientProcess.kill();
    clientProcess = null;
  }
}

module.exports = { activate, deactivate };
