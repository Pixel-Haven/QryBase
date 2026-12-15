using Microsoft.UI.Xaml;
using Microsoft.Windows.AppLifecycle;
using Windows.ApplicationModel.Activation;

namespace QryBase.App;

public partial class App : Application
{
    private MainWindow? _window;

    public App()
    {
        InitializeComponent();
    }

    protected override void OnLaunched(Microsoft.UI.Xaml.LaunchActivatedEventArgs args)
    {
        _window = new MainWindow();
        _window.Activate();

        try
        {
            var activatedArgs = AppInstance.GetCurrent().GetActivatedEventArgs();
            if (activatedArgs.Kind == ExtendedActivationKind.Protocol &&
                activatedArgs.Data is IProtocolActivatedEventArgs protocolArgs &&
                protocolArgs.Uri is Uri uri)
            {
                _window.HandleProtocolUri(uri);
            }
        }
        catch
        {
            // Unpackaged desktop launch without protocol activation metadata.
        }
    }
}
