using Microsoft.UI.Xaml;
using QryBase.App.Interop;

namespace QryBase.App;

public sealed partial class MainWindow : Window
{
    private readonly ulong _sessionHandle;

    public MainWindow()
    {
        InitializeComponent();
        _sessionHandle = QryBaseCoreInterop.qb_sqlite_open(":memory:");
        if (_sessionHandle != 0)
        {
            QryBaseCoreInterop.ExecuteQueryJson(_sessionHandle,
                "CREATE TABLE users (id TEXT PRIMARY KEY, name TEXT, role TEXT, email TEXT);");
            QryBaseCoreInterop.ExecuteQueryJson(_sessionHandle,
                "INSERT INTO users VALUES ('019ae6e1-d1af', 'Maya Lin', 'owner', 'maya@pixelhaven.dev');");
            FooterStatus.Text = $"[ Data ]  Structure  Index  + Row  ·  qrybase-core {QryBaseCoreInterop.CoreVersion()}";
        }
    }

    private void OnBeautifyClick(object sender, RoutedEventArgs e)
    {
        SqlEditor.Text = QryBaseCoreInterop.BeautifySql(SqlEditor.Text, "sqlite");
    }

    private void OnRunQueryClick(object sender, RoutedEventArgs e)
    {
        if (_sessionHandle == 0) return;
        ResultPreview.Text = QryBaseCoreInterop.ExecuteQueryJson(_sessionHandle, SqlEditor.Text, 500);
    }
}
