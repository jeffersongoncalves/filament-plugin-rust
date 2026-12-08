<?php

namespace {NAMESPACE};

use Spatie\LaravelPackageTools\Package;
use Spatie\LaravelPackageTools\PackageServiceProvider;

class {SP} extends PackageServiceProvider
{
    public function configurePackage(Package $package): void
    {
        $package
            ->name('{PACKAGE}')
            ->hasConfigFile()
            ->hasViews()
            ->hasMigrations();
    }
}
