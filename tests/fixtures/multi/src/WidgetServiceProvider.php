<?php

namespace Acme\Filament\Widget;

use Spatie\LaravelPackageTools\Package;
use Spatie\LaravelPackageTools\PackageServiceProvider;

class WidgetServiceProvider extends PackageServiceProvider
{
    public function configurePackage(Package $package): void
    {
        $package
            ->name('filament-widget')
            ->hasConfigFile()
            ->hasViews()
            ->hasMigrations();
    }
}
