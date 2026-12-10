// macbox eval fixture: one window showing index.html.
const { app, BrowserWindow } = require('electron')

app.whenReady().then(() => {
  const win = new BrowserWindow({
    width: 900,
    height: 640,
    title: 'EvalTodo',
    webPreferences: { contextIsolation: true },
  })
  win.loadFile('index.html')
})

app.on('window-all-closed', () => app.quit())
