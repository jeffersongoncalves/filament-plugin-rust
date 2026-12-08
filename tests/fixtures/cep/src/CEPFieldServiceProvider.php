<?php

namespace JeffersonGoncalves\Filament\CEPField;

use Spatie\LaravelPackageTools\Package;
use Spatie\LaravelPackageTools\PackageServiceProvider;

class CEPFieldServiceProvider extends PackageServiceProvider
{
    public function configurePackage(Package $package): void
    {
        $package
            ->name('filament-cep-field')
            ->hasConfigFile()
            ->hasViews()
            ->hasMigrations();
    }
}
